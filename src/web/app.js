(() => {
  const qs = (s) => document.querySelector(s);
  const qsa = (s) => Array.from(document.querySelectorAll(s));

  const params = new URLSearchParams(location.search);
  let token = params.get("token") || localStorage.getItem("aura_token") || "";
  let ws = null;
  let selectionMode = null;
  let dragStart = null;
  let pendingApprovalId = null;
  let isRecordingMacro = false;
  let focusedZoom = false;
  let trackpadMode = false;
  let tpX = 0.5, tpY = 0.5, tpLast = null;
  let currentFilePath = "~";
  let launchAgentInstalled = false;

  const canvas = qs("#screen-canvas");
  const ctx = canvas.getContext("2d");
  const canvasWrap = qs("#canvas-wrap");
  const selBox = qs("#selection-box");

  const api = async (path, method = "GET", body = null) => {
    const opts = {
      method,
      headers: { "X-Aura-Token": token, "Content-Type": "application/json" },
    };
    if (body !== null) opts.body = JSON.stringify(body);
    const res = await fetch(path, opts);
    if (res.status === 401) {
      qs("#auth-overlay").classList.remove("hidden");
      throw new Error("Unauthorized");
    }
    return res.json();
  };

  const showToast = (html, ms = 5500) => {
    const el = qs("#watch-toast");
    el.innerHTML = html;
    el.classList.remove("hidden");
    setTimeout(() => el.classList.add("hidden"), ms);
  };

  const appendAgentLog = (text, status = "info") => {
    const box = qs("#agent-log");
    const div = document.createElement("div");
    div.className = "log-item";
    const icon = status === "error" ? "❌" : status === "done" ? "✅" : "🤖";
    div.textContent = `${icon} ${text}`;
    box.prepend(div);
  };

  // --- Connection & Zero-Lag Frame-Dropping Stream ---
  const connect = async () => {
    try {
      await api("/api/status");
      localStorage.setItem("aura_token", token);
      qs("#auth-overlay").classList.add("hidden");
      qs("#auth-error").classList.add("hidden");
    } catch {
      qs("#auth-error").textContent = "Sai mã PIN hoặc không thể kết nối máy Host.";
      qs("#auth-error").classList.remove("hidden");
      return;
    }

    const proto = location.protocol === "https:" ? "wss" : "ws";
    ws = new WebSocket(`${proto}://${location.host}/ws?token=${encodeURIComponent(token)}`);
    ws.binaryType = "arraybuffer";

    let pendingBuf = null;
    let isDecoding = false;
    let fpsFrames = 0;
    let lastFpsTick = performance.now();
    let lastKb = 0;
    let audioCtx = null;
    let audioPlayAt = 0;
    let audioOn = false;

    const playAudioPcm16 = (bytes) => {
      if (!audioOn || !audioCtx) return;
      const samples = Math.floor(bytes.byteLength / 2);
      if (samples === 0) return;
      const view = new DataView(bytes.buffer, bytes.byteOffset, samples * 2);
      const buf = audioCtx.createBuffer(1, samples, 24000);
      const ch = buf.getChannelData(0);
      for (let i = 0; i < samples; i++) ch[i] = view.getInt16(i * 2, true) / 32768.0;
      const src = audioCtx.createBufferSource();
      src.buffer = buf;
      src.connect(audioCtx.destination);
      const now = audioCtx.currentTime;
      if (audioPlayAt < now || audioPlayAt - now > 0.25) audioPlayAt = now + 0.02;
      src.start(audioPlayAt);
      audioPlayAt += buf.duration;
    };

    qs("#btn-audio").onclick = async () => {
      audioOn = !audioOn;
      if (audioOn) {
        if (!audioCtx) audioCtx = new (window.AudioContext || window.webkitAudioContext)({ sampleRate: 24000 });
        if (audioCtx.state === "suspended") await audioCtx.resume();
      }
      qs("#btn-audio").textContent = audioOn ? "🔊 Tiếng" : "🔇 Tiếng";
      qs("#btn-audio").classList.toggle("active-mode", audioOn);
      sendInput({ kind: "audio_toggle", enabled: audioOn });
    };

    const drainFrame = async () => {
      if (isDecoding || !pendingBuf) return;
      isDecoding = true;
      const jpegBytes = pendingBuf;
      pendingBuf = null;
      lastKb = Math.round(jpegBytes.byteLength / 1024);
      try {
        const blob = new Blob([jpegBytes], { type: "image/jpeg" });
        const bmp = await createImageBitmap(blob);
        if (canvas.width !== bmp.width || canvas.height !== bmp.height) {
          canvas.width = bmp.width;
          canvas.height = bmp.height;
        }
        ctx.drawImage(bmp, 0, 0);
        bmp.close();
        fpsFrames++;
        const now = performance.now();
        if (now - lastFpsTick >= 1000) {
          const fps = Math.round((fpsFrames * 1000) / (now - lastFpsTick));
          qs("#roi-badge").textContent = `${fps} FPS • ${lastKb} KB`;
          qs("#fab-fps").textContent = `${fps} FPS`;
          fpsFrames = 0;
          lastFpsTick = now;
        }
      } catch {
        // drop bad frame
      } finally {
        isDecoding = false;
        if (pendingBuf) drainFrame();
      }
    };

    ws.onopen = () => {
      qs("#conn-dot").classList.add("online");
      qs("#fab-dot").classList.add("online");
      syncMobileLayout();
      loadDisplays();
      loadConfig();
      loadWatchdogs();
      loadMacros();
      loadDigest();
      loadSystemAll();
      loadFiles("~");
      renderShortcuts(["Enter", "Esc", "Tab", "Ctrl+C", "Cmd+S", "Cmd+Space"]);
    };

    ws.onclose = () => {
      qs("#conn-dot").classList.remove("online");
      qs("#fab-dot").classList.remove("online");
    };

    ws.onmessage = (ev) => {
      if (typeof ev.data === "string") {
        handleServerEvent(JSON.parse(ev.data));
      } else {
        const u8 = new Uint8Array(ev.data);
        if (u8.length < 2) return;
        const tag = u8[0];
        const body = u8.subarray(1);
        if (tag === 0x01) {
          pendingBuf = body;
          drainFrame();
        } else if (tag === 0x02) {
          playAudioPcm16(body);
        }
      }
    };
  };

  const handleServerEvent = (msg) => {
    if (msg.type === "frame_meta") {
      qs("#fallback-banner").classList.toggle("hidden", !msg.data.is_fallback);
    } else if (msg.type === "agent_log") {
      appendAgentLog(msg.data.message, msg.data.status);
    } else if (msg.type === "safety_prompt") {
      const d = msg.data;
      pendingApprovalId = d.approval_id;
      qs("#safety-reason").textContent = d.reason;
      qs("#safety-action").textContent = d.action;
      qs("#safety-thought").textContent = d.thought;
      qs("#safety-text").textContent = d.text || "(không có)";
      qs("#safety-modal").classList.remove("hidden");
    } else if (msg.type === "watch_alert") {
      const d = msg.data;
      showToast(`🔔 <strong>Watchdog kích hoạt!</strong><br/>${d.condition}<br/><em>${d.summary}</em>`, 10000);
      if ("Notification" in window && Notification.permission === "granted") {
        new Notification("AuraRemote Watchdog", { body: `${d.condition}: ${d.summary}` });
      }
      loadWatchdogs();
    }
  };

  const sendInput = (payload) => {
    if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(payload));
  };

  // --- Canvas Pointer & Keyboard ---
  const getNormCoords = (clientX, clientY) => {
    const r = canvas.getBoundingClientRect();
    return {
      x: Math.max(0, Math.min(1, (clientX - r.left) / r.width)),
      y: Math.max(0, Math.min(1, (clientY - r.top) / r.height)),
      px: clientX - r.left,
      py: clientY - r.top,
    };
  };

  canvas.addEventListener("pointerdown", (e) => {
    const pt = getNormCoords(e.clientX, e.clientY);
    if (selectionMode) {
      dragStart = pt;
      selBox.classList.remove("hidden");
      selBox.style.left = `${pt.px}px`;
      selBox.style.top = `${pt.py}px`;
      selBox.style.width = "0px";
      selBox.style.height = "0px";
      return;
    }
    if (trackpadMode) {
      tpLast = { x: e.clientX, y: e.clientY, moved: false };
      return;
    }
    const button = e.button === 2 ? "right" : e.button === 1 ? "middle" : "left";
    sendInput({ kind: "mouse_down", x: pt.x, y: pt.y, button });
  });

  canvas.addEventListener("pointermove", (e) => {
    const pt = getNormCoords(e.clientX, e.clientY);
    if (selectionMode && dragStart) {
      selBox.style.left = `${Math.min(dragStart.px, pt.px)}px`;
      selBox.style.top = `${Math.min(dragStart.py, pt.py)}px`;
      selBox.style.width = `${Math.abs(pt.px - dragStart.px)}px`;
      selBox.style.height = `${Math.abs(pt.py - dragStart.py)}px`;
      return;
    }
    if (trackpadMode && tpLast) {
      const dx = (e.clientX - tpLast.x) / Math.max(240, canvas.clientWidth * 0.75);
      const dy = (e.clientY - tpLast.y) / Math.max(160, canvas.clientHeight * 0.75);
      if (Math.abs(dx) > 0.002 || Math.abs(dy) > 0.002) tpLast.moved = true;
      tpX = Math.max(0, Math.min(1, tpX + dx));
      tpY = Math.max(0, Math.min(1, tpY + dy));
      tpLast.x = e.clientX;
      tpLast.y = e.clientY;
      sendInput({ kind: "mouse_move", x: tpX, y: tpY });
      return;
    }
    if (e.buttons > 0 || e.pointerType === "mouse") {
      sendInput({ kind: "mouse_move", x: pt.x, y: pt.y });
    }
  });

  canvas.addEventListener("pointerup", async (e) => {
    const pt = getNormCoords(e.clientX, e.clientY);
    if (selectionMode && dragStart) {
      const x = Math.min(dragStart.x, pt.x);
      const y = Math.min(dragStart.y, pt.y);
      const w = Math.abs(pt.x - dragStart.x);
      const h = Math.abs(pt.y - dragStart.y);
      const mode = selectionMode;
      dragStart = null;
      selBox.classList.add("hidden");
      setSelectionMode(null);
      if (w < 0.02 || h < 0.02) return;

      if (mode === "circle") {
        activateTab("vision");
        qs("#vision-result").textContent = "⏳ Đang phân tích vùng đã khoanh bằng AI...";
        const res = await api("/api/ai/circle", "POST", {
          x, y, w, h,
          mode: qs("#circle-mode").value,
          question: qs("#circle-question").value,
        });
        qs("#vision-result").textContent = res.ok ? res.result : `Lỗi: ${res.error}`;
      } else if (mode === "blur") {
        await api("/api/privacy", "POST", { x, y, w, h, label: "Manual Blur" });
        showToast("🕶️ Đã thêm vùng che mờ Privacy Blur.");
      }
      return;
    }
    if (trackpadMode) {
      if (tpLast && !tpLast.moved) {
        sendInput({ kind: "click", x: tpX, y: tpY, button: "left" });
      }
      tpLast = null;
      return;
    }
    const button = e.button === 2 ? "right" : e.button === 1 ? "middle" : "left";
    sendInput({ kind: "mouse_up", x: pt.x, y: pt.y, button });
  });

  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    sendInput({ kind: "scroll", dx: Math.round(-e.deltaX / 3), dy: Math.round(-e.deltaY / 3) });
  }, { passive: false });

  window.addEventListener("keydown", (e) => {
    if (["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement.tagName)) return;
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    e.preventDefault();
    const modifiers = [];
    if (e.metaKey) modifiers.push("cmd");
    if (e.ctrlKey) modifiers.push("ctrl");
    if (e.altKey) modifiers.push("alt");
    if (e.shiftKey) modifiers.push("shift");
    if (e.key.length === 1 && modifiers.length === 0) {
      sendInput({ kind: "type_text", text: e.key });
    } else {
      sendInput({ kind: "key_press", key: e.key, modifiers });
    }
  });

  // --- Navigation & Toolbar ---
  const setSelectionMode = (mode) => {
    selectionMode = selectionMode === mode ? null : mode;
    qs("#btn-circle").classList.toggle("active-mode", selectionMode === "circle");
    qs("#btn-blur-box").classList.toggle("active-mode", selectionMode === "blur");
  };

  const activateTab = (name) => {
    qs("#ai-drawer").classList.remove("hidden");
    qsa(".nav-btn").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
    qsa(".tab-panel").forEach((p) => p.classList.toggle("active", p.id === `tab-${name}`));
    if (name === "system") loadSystemAll();
  };

  qsa(".nav-btn").forEach((b) => b.addEventListener("click", () => activateTab(b.dataset.tab)));
  qs("#btn-toggle-drawer").addEventListener("click", () => qs("#ai-drawer").classList.toggle("hidden"));
  qs("#btn-circle").addEventListener("click", () => setSelectionMode("circle"));
  qs("#btn-blur-box").addEventListener("click", () => setSelectionMode("blur"));
  qs("#btn-kbd").addEventListener("click", () => qs("#shortcut-bar").classList.toggle("hidden"));
  qs("#btn-close-kbd").addEventListener("click", () => qs("#shortcut-bar").classList.add("hidden"));

  // Auto-collapse topbar & drawer on compact mobile / landscape screens so desktop fills 98% of screen
  const setTopbarCollapsed = (collapsed) => {
    document.body.classList.toggle("topbar-collapsed", collapsed);
    qs("#btn-mobile-menu").classList.toggle("hidden", !collapsed);
  };

  const syncMobileLayout = () => {
    const isCompact = window.innerWidth <= 900 || window.innerHeight <= 520;
    if (isCompact) {
      qs("#ai-drawer").classList.add("hidden");
      setTopbarCollapsed(true);
    } else {
      setTopbarCollapsed(false);
    }
  };

  window.addEventListener("resize", syncMobileLayout);
  qs("#btn-mobile-menu").addEventListener("click", () => setTopbarCollapsed(false));
  qs("#btn-hide-topbar").addEventListener("click", () => setTopbarCollapsed(true));

  // Full-Screen Virtual Trackpad Mode (entire screen glides cursor; only tiny 32px pill bar at bottom)
  const setTrackpadMode = (on) => {
    trackpadMode = on;
    qs("#trackpad-dock").classList.toggle("hidden", !on);
    qs("#btn-trackpad").classList.toggle("active-mode", on);
    if (on && (window.innerWidth <= 900 || window.innerHeight <= 520)) {
      setTopbarCollapsed(true);
    }
  };
  qs("#btn-trackpad").addEventListener("click", () => setTrackpadMode(!trackpadMode));
  qs("#btn-close-trackpad").addEventListener("click", () => setTrackpadMode(false));
  qs("#tp-left").addEventListener("click", () => sendInput({ kind: "click", x: tpX, y: tpY, button: "left" }));
  qs("#tp-double").addEventListener("click", () => sendInput({ kind: "double_click", x: tpX, y: tpY }));
  qs("#tp-right").addEventListener("click", () => sendInput({ kind: "click", x: tpX, y: tpY, button: "right" }));

  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.register("/sw.js").catch(() => {});
  }

  // Smart Mobile Focus
  qs("#btn-focus").addEventListener("click", async () => {
    if (focusedZoom) {
      canvasWrap.style.transform = "scale(1) translate(0, 0)";
      focusedZoom = false;
      return;
    }
    showToast("🔍 AI đang định vị vùng thao tác chính...");
    const res = await api("/api/ai/focus", "POST", {});
    if (res.ok && res.focus) {
      const f = res.focus;
      const scale = Math.min(2.2, Math.max(1.25, 0.85 / Math.max(f.w, f.h)));
      canvasWrap.style.transform = `scale(${scale}) translate(${-f.x * canvas.clientWidth * 0.6}px, ${-f.y * canvas.clientHeight * 0.6}px)`;
      focusedZoom = true;
      renderShortcuts(f.suggested_shortcuts || []);
      qs("#shortcut-bar").classList.remove("hidden");
      showToast(`🔍 Focus: <strong>${f.context_label}</strong>`);
    } else {
      showToast(`⚠️ Smart Focus cần cấu hình AI: ${res.error || ""}`);
    }
  });

  const renderShortcuts = (list) => {
    const wrap = qs("#shortcut-buttons");
    wrap.innerHTML = "";
    list.forEach((sc) => {
      const b = document.createElement("button");
      b.className = "btn md";
      b.textContent = sc;
      b.onclick = () => {
        const parts = sc.split("+").map((p) => p.trim());
        const key = parts.pop();
        sendInput({ kind: "key_press", key, modifiers: parts });
      };
      wrap.appendChild(b);
    });
  };

  qs("#quick-type-send").addEventListener("click", () => {
    const inp = qs("#quick-type-input");
    if (inp.value) {
      sendInput({ kind: "type_text", text: inp.value });
      inp.value = "";
    }
  });

  // --- 1. AI Hybrid Agent & AX Tree ---
  qs("#btn-agent-run").addEventListener("click", async () => {
    const goal = qs("#agent-input").value.trim();
    if (!goal) return;
    qs("#agent-input").value = "";
    await api("/api/ai/agent", "POST", { goal });
  });
  qsa(".chip-btn:not(.shell-quick)").forEach((b) => {
    b.addEventListener("click", () => {
      qs("#agent-input").value = b.dataset.prompt;
      qs("#btn-agent-run").click();
    });
  });

  qs("#btn-voice").addEventListener("click", () => {
    const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
    if (!SR) return showToast("⚠️ Trình duyệt không hỗ trợ Web Speech API.");
    const rec = new SR();
    rec.lang = "vi-VN";
    rec.onresult = (ev) => { qs("#agent-input").value = ev.results[0][0].transcript; };
    rec.start();
    showToast("🎤 Đang nghe lệnh giọng nói...", 3500);
  });

  qs("#btn-ax-refresh").addEventListener("click", async () => {
    qs("#ax-box").textContent = "⏳ Đang đọc cây Accessibility Tree từ macOS...";
    const res = await api("/api/system/ax");
    qs("#ax-box").textContent = res.tree || "Không có dữ liệu.";
  });

  const sendApproval = async (approved) => {
    qs("#safety-modal").classList.add("hidden");
    if (!pendingApprovalId) return;
    await api("/api/ai/approve", "POST", { approval_id: pendingApprovalId, approved });
    pendingApprovalId = null;
  };
  qs("#safety-approve").addEventListener("click", () => sendApproval(true));
  qs("#safety-reject").addEventListener("click", () => sendApproval(false));

  // --- 2. Remote Native Terminal ---
  const runShell = async (cmd, force = false) => {
    const cwd = qs("#shell-cwd").value.trim();
    const out = qs("#shell-output");
    out.textContent = `$ ${cmd}\n⏳ Đang chạy...`;
    const res = await api("/api/shell", "POST", { command: cmd, cwd: cwd || null, force });
    if (res.requires_confirmation) {
      if (confirm(`🛡️ Safety Guard cảnh báo: ${res.reason}\n\nBạn có chắc chắn muốn chạy lệnh:\n${cmd}`)) {
        return runShell(cmd, true);
      }
      out.textContent = `🛑 Đã hủy lệnh nhạy cảm: ${cmd}`;
      return;
    }
    if (res.ok && res.result) {
      const r = res.result;
      out.textContent = `$ ${r.command}  [exit ${r.exit_code}]\n${r.stdout}${r.stderr ? "\n[stderr]\n" + r.stderr : ""}`;
    } else {
      out.textContent = `❌ Lỗi: ${res.error}`;
    }
  };

  qs("#btn-shell-run").addEventListener("click", () => {
    const cmd = qs("#shell-input").value.trim();
    if (cmd) runShell(cmd);
  });
  qs("#shell-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") qs("#btn-shell-run").click();
  });
  qs("#btn-shell-clear").addEventListener("click", () => { qs("#shell-output").textContent = ""; });
  qsa(".shell-quick").forEach((b) => b.addEventListener("click", () => {
    qs("#shell-input").value = b.dataset.cmd;
    runShell(b.dataset.cmd);
  }));

  // --- 3. Files & Bidirectional Clipboard ---
  qs("#btn-clip-pull").addEventListener("click", async () => {
    const res = await api("/api/clipboard");
    qs("#clip-text").value = res.text || "";
    try { await navigator.clipboard.writeText(res.text || ""); } catch {}
    showToast("📋 Đã lấy Clipboard từ Host về máy bạn!");
  });
  qs("#btn-clip-push").addEventListener("click", async () => {
    const text = qs("#clip-text").value;
    await api("/api/clipboard", "POST", { text });
    showToast("📋 Đã gửi Clipboard lên máy Host!");
  });

  const loadFiles = async (path) => {
    const res = await api(`/api/files?path=${encodeURIComponent(path)}`);
    if (!res.ok) return showToast(`❌ Không mở được thư mục: ${res.error}`);
    currentFilePath = res.path;
    qs("#file-path").value = currentFilePath;
    const box = qs("#file-list");
    box.innerHTML = "";
    (res.entries || []).slice(0, 80).forEach((e) => {
      const row = document.createElement("div");
      row.className = "list-item";
      const label = document.createElement("span");
      label.textContent = `${e.is_dir ? "📁" : "📄"} ${e.name}`;
      label.style.cursor = e.is_dir ? "pointer" : "default";
      if (e.is_dir) label.onclick = () => loadFiles(e.path);
      row.appendChild(label);
      if (!e.is_dir) {
        const dl = document.createElement("a");
        dl.className = "btn sm";
        dl.textContent = "⬇ Tải";
        dl.href = `/api/files/download?path=${encodeURIComponent(e.path)}&token=${encodeURIComponent(token)}`;
        row.appendChild(dl);
      }
      box.appendChild(row);
    });
  };
  qs("#btn-file-go").addEventListener("click", () => loadFiles(qs("#file-path").value.trim() || "~"));
  qs("#btn-file-up").addEventListener("click", () => {
    const parts = currentFilePath.split("/").filter(Boolean);
    parts.pop();
    loadFiles("/" + parts.join("/"));
  });
  qs("#btn-file-upload").addEventListener("click", () => qs("#file-upload-input").click());
  qs("#file-upload-input").addEventListener("change", (e) => {
    const file = e.target.files[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = async () => {
      const b64 = reader.result.split(",")[1];
      const res = await api("/api/files/upload", "POST", {
        dir: currentFilePath,
        filename: file.name,
        data_b64: b64,
      });
      if (res.ok) {
        showToast(`📤 Đã tải lên: ${file.name}`);
        loadFiles(currentFilePath);
      }
    };
    reader.readAsDataURL(file);
  });

  // --- 4. System Control Center ---
  const loadSystemAll = async () => {
    const [st, pr, ap] = await Promise.all([
      api("/api/system/stats"),
      api("/api/system/processes"),
      api("/api/system/apps"),
    ]);
    if (st.ok && st.stats) {
      const s = st.stats;
      qs("#stat-cpu").textContent = s.cpu_load;
      qs("#stat-mem").textContent = s.memory_summary;
      qs("#stat-batt").textContent = s.battery;
      qs("#stat-os").textContent = `${s.hostname} • ${s.os}`;
      qs("#vol-slider").value = s.volume;
      qs("#vol-val").textContent = s.volume;
      launchAgentInstalled = s.launch_agent_installed;
      qs("#btn-launchagent").textContent = launchAgentInstalled
        ? "✅ Đang bật tự chạy nền 24/7 (Bấm để tắt)"
        : "🚀 Bật tự khởi động nền 24/7 (LaunchAgent)";
    }
    const appWrap = qs("#app-list");
    appWrap.innerHTML = "";
    (ap.apps || []).forEach((a) => {
      const b = document.createElement("button");
      b.className = `btn sm ${a.active ? "primary" : ""}`;
      b.textContent = a.name;
      b.onclick = async () => {
        await api("/api/system/apps/focus", "POST", { name: a.name });
        showToast(`🪟 Đã chuyển sang ${a.name}`);
      };
      appWrap.appendChild(b);
    });
    const procBox = qs("#proc-list");
    procBox.innerHTML = "";
    (pr.processes || []).forEach((p) => {
      const row = document.createElement("div");
      row.className = "list-item";
      row.innerHTML = `<span class="mono">${p.command} <span class="muted">(${p.cpu} / ${p.mem})</span></span>`;
      const kill = document.createElement("button");
      kill.className = "btn sm danger";
      kill.textContent = "Kill";
      kill.onclick = async () => {
        if (!confirm(`Buộc dừng tiến trình ${p.command} (PID ${p.pid})?`)) return;
        await api("/api/system/kill", "POST", { pid: p.pid });
        showToast(`⚡ Đã dừng ${p.command}`);
        loadSystemAll();
      };
      row.appendChild(kill);
      procBox.appendChild(row);
    });
  };
  qs("#btn-sys-refresh").addEventListener("click", loadSystemAll);
  qs("#vol-slider").addEventListener("change", async (e) => {
    const level = parseInt(e.target.value, 10);
    qs("#vol-val").textContent = level;
    await api("/api/system/volume", "POST", { level });
  });
  qsa(".power-btn").forEach((b) => b.addEventListener("click", async () => {
    const res = await api("/api/system/power", "POST", { action: b.dataset.act });
    showToast(res.ok ? `⚡ ${res.message}` : `❌ ${res.error}`);
  }));
  qs("#btn-app-launch").addEventListener("click", async () => {
    const name = qs("#app-launch-input").value.trim();
    if (!name) return;
    await api("/api/system/apps/focus", "POST", { name });
    qs("#app-launch-input").value = "";
    showToast(`🚀 Đang mở ${name}...`);
  });
  qs("#btn-launchagent").addEventListener("click", async () => {
    const res = await api("/api/system/launchagent", "POST", { enable: !launchAgentInstalled });
    if (res.ok) {
      showToast(res.installed ? "✅ Đã cài LaunchAgent tự chạy nền 24/7!" : "Đã gỡ LaunchAgent.");
      loadSystemAll();
    }
  });

  // --- 5. Vision, Watchdog, Macros & Digest ---
  qs("#btn-copy-vision").addEventListener("click", () => {
    navigator.clipboard.writeText(qs("#vision-result").textContent);
    showToast("📋 Đã copy kết quả vào clipboard!");
  });
  qs("#btn-privacy-scan").addEventListener("click", async () => {
    showToast("🛡️ AI đang quét mật khẩu / API key...");
    const res = await api("/api/ai/privacy-scan", "POST", {});
    showToast(res.ok ? `🛡️ Đã che mờ ${res.added} vùng nhạy cảm.` : `Lỗi: ${res.error}`);
  });

  const loadWatchdogs = async () => {
    const res = await api("/api/watchdog");
    const box = qs("#watch-list");
    box.innerHTML = "";
    (res.rules || []).forEach((r) => {
      const row = document.createElement("div");
      row.className = "list-item";
      row.innerHTML = `<span>${r.active ? "🟢" : "✅"} ${r.condition}</span>`;
      const del = document.createElement("button");
      del.className = "btn sm danger";
      del.textContent = "×";
      del.onclick = async () => { await api(`/api/watchdog/${r.id}`, "DELETE"); loadWatchdogs(); };
      row.appendChild(del);
      box.appendChild(row);
    });
  };
  qs("#btn-watch-add").addEventListener("click", async () => {
    const cond = qs("#watch-input").value.trim();
    if (!cond) return;
    if ("Notification" in window && Notification.permission === "default") Notification.requestPermission();
    await api("/api/watchdog", "POST", { condition: cond });
    qs("#watch-input").value = "";
    loadWatchdogs();
  });

  const loadMacros = async () => {
    const res = await api("/api/macros");
    isRecordingMacro = !!res.recording;
    qs("#btn-macro-rec").textContent = isRecordingMacro ? "⏹ Dừng" : "⏺ Ghi";
    const box = qs("#macro-list");
    box.innerHTML = "";
    (res.macros || []).forEach((m) => {
      const row = document.createElement("div");
      row.className = "list-item";
      row.innerHTML = `<span>⚡ ${m.name} (${m.steps.length})</span>`;
      const btns = document.createElement("div");
      btns.className = "row gap";
      const run = document.createElement("button");
      run.className = "btn sm primary";
      run.textContent = "▶";
      run.onclick = () => api(`/api/macros/${m.id}/run`, "POST", { adaptive: qs("#macro-adaptive").checked });
      const del = document.createElement("button");
      del.className = "btn sm danger";
      del.textContent = "×";
      del.onclick = async () => { await api(`/api/macros/${m.id}`, "DELETE"); loadMacros(); };
      btns.append(run, del);
      row.appendChild(btns);
      box.appendChild(row);
    });
  };
  qs("#btn-macro-rec").addEventListener("click", async () => {
    if (!isRecordingMacro) {
      const name = qs("#macro-name").value.trim() || `Macro ${new Date().toLocaleTimeString()}`;
      await api("/api/macros/record/start", "POST", { name });
    } else {
      await api("/api/macros/record/stop", "POST", { description: "Recorded via AuraRemote" });
      qs("#macro-name").value = "";
    }
    loadMacros();
  });

  let latestDigestMd = "";
  const loadDigest = async () => {
    const res = await api("/api/digest");
    latestDigestMd = res.markdown || "";
    qs("#digest-box").textContent = latestDigestMd;
  };
  qs("#btn-digest-refresh").addEventListener("click", loadDigest);
  qs("#btn-digest-dl").addEventListener("click", () => {
    const blob = new Blob([latestDigestMd], { type: "text/markdown" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = "auraremote-session-digest.md";
    a.click();
  });

  // --- 6. Displays & Settings ---
  const loadDisplays = async () => {
    const res = await api("/api/displays");
    const sel = qs("#display-select");
    sel.innerHTML = "";
    (res.displays || []).forEach((d) => {
      const opt = document.createElement("option");
      opt.value = d.id;
      opt.textContent = `🖥 ${d.id}: ${d.name} (${d.width}x${d.height})`;
      if (d.id === res.active) opt.selected = true;
      sel.appendChild(opt);
    });
  };
  qs("#display-select").addEventListener("change", async (e) => {
    const id = parseInt(e.target.value, 10);
    await api("/api/displays/select", "POST", { id });
    showToast(`🖥 Đã chuyển sang màn hình #${id}`);
  });

  const loadConfig = async () => {
    const res = await api("/api/config");
    qs("#cfg-provider").value = res.ai.provider;
    qs("#cfg-baseurl").value = res.ai.base_url;
    qs("#cfg-model").value = res.ai.model;
    qs("#cfg-apikey").value = res.ai.api_key || "";
    qs("#cfg-safety").checked = res.ai.safety_guard;
    qs("#cfg-roi").checked = res.stream.smart_roi_enabled;
    qs("#cfg-privacy").checked = res.stream.privacy_blur_enabled;
    qs("#ai-badge").textContent = `AI: ${res.ai.model}`;
  };

  qs("#cfg-provider").addEventListener("change", (e) => {
    const v = e.target.value;
    if (v === "local_open_ai") {
      qs("#cfg-baseurl").value = "http://localhost:11434/v1";
      qs("#cfg-model").value = "qwen2.5vl";
    } else if (v === "gemini") {
      qs("#cfg-baseurl").value = "https://generativelanguage.googleapis.com/v1beta";
      qs("#cfg-model").value = "gemini-2.5-flash";
    } else if (v === "open_ai") {
      qs("#cfg-baseurl").value = "https://api.openai.com/v1";
      qs("#cfg-model").value = "gpt-4o-mini";
    } else if (v === "anthropic") {
      qs("#cfg-baseurl").value = "https://api.anthropic.com/v1";
      qs("#cfg-model").value = "claude-3-5-sonnet-latest";
    }
  });

  qs("#btn-save-cfg").addEventListener("click", async () => {
    const preset = qs("#cfg-speed-preset").value;
    const presetMap = {
      ultra60: { fps: 60, base_quality: 60, roi_text_quality: 85, scale_width: 1280 },
      balanced: { fps: 30, base_quality: 65, roi_text_quality: 88, scale_width: 1280 },
      fast4g: { fps: 30, base_quality: 52, roi_text_quality: 78, scale_width: 960 },
      crisp: { fps: 30, base_quality: 82, roi_text_quality: 92, scale_width: 1600 },
    };
    const p = presetMap[preset] || presetMap.balanced;
    await api("/api/config", "POST", {
      ai: {
        provider: qs("#cfg-provider").value,
        base_url: qs("#cfg-baseurl").value.trim(),
        model: qs("#cfg-model").value.trim(),
        api_key: qs("#cfg-apikey").value.trim(),
        safety_guard: qs("#cfg-safety").checked,
        max_agent_steps: 12,
      },
      stream: {
        fps: p.fps,
        base_quality: p.base_quality,
        roi_text_quality: p.roi_text_quality,
        smart_roi_enabled: qs("#cfg-roi").checked,
        privacy_blur_enabled: qs("#cfg-privacy").checked,
        scale_width: p.scale_width,
      },
    });
    qs("#cfg-status").textContent = "✅ Đã lưu & áp dụng tốc độ stream mới!";
    loadConfig();
  });

  qs("#btn-clear-blur").addEventListener("click", async () => {
    await api("/api/privacy", "DELETE");
    showToast("🧹 Đã xóa toàn bộ vùng Privacy Blur.");
  });

  // Auth form submit
  qs("#auth-form").addEventListener("submit", (e) => {
    e.preventDefault();
    token = qs("#pin-input").value.trim();
    connect();
  });

  if (token) connect();
})();
