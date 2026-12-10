(() => {
  const DICT = window.MCUDECK_I18N || { en: {}, id: {} };
  const prefersReduced =
    window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // 0. Language state (URL ?lang=id|en > localStorage > default 'en')
  const urlLang = new URLSearchParams(window.location.search).get("lang");
  let currentLang =
    urlLang === "id" || urlLang === "en"
      ? urlLang
      : localStorage.getItem("mcudeck_lang") === "id"
        ? "id"
        : "en";

  function t(key) {
    return (DICT[currentLang] && DICT[currentLang][key]) || (DICT.en && DICT.en[key]) || key;
  }

  function setMultilineText(el, text) {
    el.textContent = "";
    const lines = String(text).split("\n");
    lines.forEach((line, idx) => {
      if (idx > 0) el.appendChild(document.createElement("br"));
      el.appendChild(document.createTextNode(line));
    });
  }

  function setChipParts(el, parts) {
    if (!el) return;
    el.textContent = "";
    for (const part of parts) {
      if (part.strong) {
        const s = document.createElement("strong");
        s.textContent = part.text;
        el.appendChild(s);
      } else {
        el.appendChild(document.createTextNode(part.text));
      }
    }
  }

  function applyLanguage(lang) {
    currentLang = lang === "id" ? "id" : "en";
    localStorage.setItem("mcudeck_lang", currentLang);
    document.documentElement.lang = currentLang;

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      if (key) el.textContent = t(key);
    });

    document.querySelectorAll("[data-i18n-lines]").forEach((el) => {
      const key = el.getAttribute("data-i18n-lines");
      if (key) setMultilineText(el, t(key));
    });

    document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
      const key = el.getAttribute("data-i18n-placeholder");
      if (key) el.setAttribute("placeholder", t(key));
    });

    document.querySelectorAll("[data-lang-btn]").forEach((btn) => {
      const isMatch = btn.getAttribute("data-lang-btn") === currentLang;
      btn.classList.toggle("active", isMatch);
      btn.setAttribute("aria-pressed", isMatch ? "true" : "false");
    });

    renderBuilder();
    updateStreamBtnLabel();
  }

  document.querySelectorAll("[data-lang-btn]").forEach((btn) => {
    btn.addEventListener("click", () => {
      applyLanguage(btn.getAttribute("data-lang-btn") || "en");
    });
  });

  // 1. Top scroll progress hairline
  const scrollBar = document.querySelector(".scroll-progress");
  if (scrollBar) {
    let ticking = false;
    const updateProgress = () => {
      const maxScroll = Math.max(1, document.documentElement.scrollHeight - window.innerHeight);
      const ratio = Math.min(1, Math.max(0, window.scrollY / maxScroll));
      scrollBar.style.transform = `scaleX(${ratio.toFixed(4)})`;
      ticking = false;
    };
    window.addEventListener(
      "scroll",
      () => {
        if (!ticking) {
          ticking = true;
          requestAnimationFrame(updateProgress);
        }
      },
      { passive: true }
    );
    updateProgress();
  }

  // 2. Scroll reveal observer
  const reveals = document.querySelectorAll(".reveal");
  if ("IntersectionObserver" in window && reveals.length > 0) {
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) {
            e.target.classList.add("in-view");
            io.unobserve(e.target);
          }
        }
      },
      { threshold: 0.1 }
    );
    reveals.forEach((el) => io.observe(el));
  } else {
    reveals.forEach((el) => el.classList.add("in-view"));
  }

  // 3. Copy buttons across all pages
  document.querySelectorAll("[data-copy-target]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const targetId = btn.getAttribute("data-copy-target");
      const el = document.getElementById(targetId);
      if (!el) return;
      const text = el.textContent.trim();
      try {
        await navigator.clipboard.writeText(text);
        const orig = btn.textContent;
        btn.textContent = t("copied");
        setTimeout(() => {
          const i18nKey = btn.getAttribute("data-i18n");
          btn.textContent = i18nKey ? t(i18nKey) : orig;
        }, 1400);
      } catch {
        btn.textContent = "Ctrl+C";
      }
    });
  });

  // 4. Live UART TX/RX square-wave canvas engine
  const uartCanvases = Array.from(document.querySelectorAll("[data-uart-wave]"));
  let uartBurst = 0;
  let uartBaudFactor = 1;
  let uartPhase = 0;

  function triggerUartBurst(strength = 1.0) {
    uartBurst = Math.min(1.6, Math.max(uartBurst, strength));
  }

  function renderUartFrame() {
    if (uartCanvases.length === 0) return;
    uartPhase += (0.08 + uartBurst * 0.18) * uartBaudFactor;
    if (uartBurst > 0.01) {
      uartBurst *= 0.94;
    } else {
      uartBurst = 0;
    }

    for (const canvas of uartCanvases) {
      const rect = canvas.getBoundingClientRect();
      if (rect.width < 10 || rect.height < 8) continue;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const targetW = Math.round(rect.width * dpr);
      const targetH = Math.round(rect.height * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      const ctx = canvas.getContext("2d");
      if (!ctx) continue;
      ctx.save();
      ctx.scale(dpr, dpr);
      const w = rect.width;
      const h = rect.height;
      ctx.clearRect(0, 0, w, h);

      const bitW = Math.max(8, Math.round(14 / Math.sqrt(uartBaudFactor)));
      const cols = Math.ceil(w / bitW) + 2;
      const shift = Math.floor(uartPhase);
      const subPx = (uartPhase - shift) * bitW;

      const drawTrace = (yBase, amp, color, salt, activeAmp) => {
        ctx.beginPath();
        ctx.strokeStyle = color;
        ctx.lineWidth = 1.6;
        let prevY = yBase;
        for (let i = 0; i < cols; i++) {
          const idx = i + shift;
          const x = i * bitW - subPx;
          // Deterministic UART bit pattern: calm idle HIGH with periodic frames, dense on burst
          const hash = Math.sin(idx * 12.9898 + salt * 78.233) * 43758.5453;
          const frac = hash - Math.floor(hash);
          const inFrame = (idx + salt) % 16 < (uartBurst > 0.08 ? 11 : 4);
          const bit = inFrame && frac > (uartBurst > 0.08 ? 0.32 : 0.45) ? 1 : 0;
          const y = bit ? yBase - amp * activeAmp : yBase;
          if (i === 0) {
            ctx.moveTo(x, y);
          } else {
            if (y !== prevY) ctx.lineTo(x, prevY);
            ctx.lineTo(x, y);
          }
          prevY = y;
        }
        ctx.stroke();
      };

      const energy = 0.55 + Math.min(0.45, uartBurst * 0.45);
      drawTrace(h * 0.42, h * 0.28, "#c9a45a", 1, energy);
      drawTrace(h * 0.86, h * 0.24, "#8f8a84", 7, 0.45 + Math.min(0.5, uartBurst * 0.5));
      ctx.restore();
    }

    if (!prefersReduced) {
      requestAnimationFrame(renderUartFrame);
    }
  }

  if (uartCanvases.length > 0) {
    renderUartFrame();
  }

  // 5. Animated MCP packet-flow strip
  const pfNodes = Array.from(document.querySelectorAll("[data-pf-node]"));
  const pfWires = Array.from(document.querySelectorAll("[data-pf-wire]"));
  let pfTimers = [];

  function animatePacketFlow() {
    if (pfNodes.length < 4 || prefersReduced) return;
    pfTimers.forEach(clearTimeout);
    pfTimers = [];

    const clearAll = () => {
      pfNodes.forEach((n) => n.classList.remove("active"));
      pfWires.forEach((w) => w.classList.remove("pulse-fwd", "pulse-rev"));
    };

    const pulseWire = (idx, dir) => {
      const w = pfWires[idx];
      if (!w) return;
      w.classList.remove("pulse-fwd", "pulse-rev");
      void w.offsetWidth;
      w.classList.add(dir === "fwd" ? "pulse-fwd" : "pulse-rev");
    };

    clearAll();
    const steps = [
      [0, () => { pfNodes[0].classList.add("active"); pulseWire(0, "fwd"); }],
      [110, () => { pfNodes[0].classList.remove("active"); pfNodes[1].classList.add("active"); pulseWire(1, "fwd"); }],
      [220, () => { pfNodes[1].classList.remove("active"); pfNodes[2].classList.add("active"); pulseWire(2, "fwd"); }],
      [330, () => { pfNodes[2].classList.remove("active"); pfNodes[3].classList.add("active"); }],
      [480, () => { pfNodes[3].classList.remove("active"); pfNodes[2].classList.add("active"); pulseWire(2, "rev"); }],
      [590, () => { pfNodes[2].classList.remove("active"); pfNodes[1].classList.add("active"); pulseWire(1, "rev"); }],
      [700, () => { pfNodes[1].classList.remove("active"); pfNodes[0].classList.add("active"); pulseWire(0, "rev"); }],
      [880, clearAll],
    ];

    for (const [delay, fn] of steps) {
      pfTimers.push(setTimeout(fn, delay));
    }
  }

  // 6. Subtle desktop cursor parallax on the 3 hero control chips
  const heroStage = document.querySelector(".hero-stage");
  const heroChips = Array.from(document.querySelectorAll(".hero-stage .ctrl-chip"));
  if (
    heroStage &&
    heroChips.length > 0 &&
    !prefersReduced &&
    window.matchMedia &&
    window.matchMedia("(pointer: fine)").matches
  ) {
    const depths = [5, -4, 6];
    let rafParallax = null;
    let targetX = 0;
    let targetY = 0;

    const applyParallax = () => {
      heroChips.forEach((chip, i) => {
        const d = depths[i] || 4;
        chip.style.setProperty("--px", `${(targetX * d).toFixed(2)}px`);
        chip.style.setProperty("--py", `${(targetY * d).toFixed(2)}px`);
      });
      rafParallax = null;
    };

    heroStage.addEventListener("pointermove", (e) => {
      if (window.innerWidth <= 768) return;
      const r = heroStage.getBoundingClientRect();
      targetX = ((e.clientX - r.left) / r.width - 0.5) * 2;
      targetY = ((e.clientY - r.top) / r.height - 0.5) * 2;
      if (!rafParallax) rafParallax = requestAnimationFrame(applyParallax);
    });

    heroStage.addEventListener("pointerleave", () => {
      targetX = 0;
      targetY = 0;
      if (!rafParallax) rafParallax = requestAnimationFrame(applyParallax);
    });
  }

  // 7. Hero live control chips (Board / Baud / Transport)
  const boards = [
    { label: "ESP32-S3", vidpid: "303a:1001", port: "COM5 / ttyACM0", hint: "Espressif Native USB JTAG/Serial" },
    { label: "WCH CH340", vidpid: "1a86:7523", port: "COM3 / ttyUSB0", hint: "WCH CH340 (ESP32 / Arduino clone)" },
    { label: "CP2102", vidpid: "10c4:ea60", port: "COM4 / ttyUSB0", hint: "Silicon Labs CP2102/CP2104" },
    { label: "Arduino Uno", vidpid: "2341:0043", port: "COM6 / ttyACM0", hint: "Arduino Uno" },
    { label: "RP2040 Pico", vidpid: "2e8a:0005", port: "COM7 / ttyACM0", hint: "Raspberry Pi Pico (RP2040)" },
  ];
  const bauds = [115200, 9600, 57600, 921600];
  const baudFactors = [1.0, 0.45, 0.75, 1.85];
  let boardIdx = 0;
  let baudIdx = 0;
  let virtualMode = true;

  const chipBoardVal = document.getElementById("chip-board-val");
  const chipBaudVal = document.getElementById("chip-baud-val");
  const chipModeVal = document.getElementById("chip-mode-val");
  const simMeta = document.getElementById("sim-meta");
  const simPortLabel = document.getElementById("sim-port-label");

  function flashChip(el) {
    if (!el) return;
    el.classList.add("chip-flash");
    setTimeout(() => el.classList.remove("chip-flash"), 180);
  }

  function syncHeroState() {
    const b = boards[boardIdx];
    const baud = bauds[baudIdx];
    uartBaudFactor = baudFactors[baudIdx] || 1.0;
    const activePort = virtualMode ? "tcp://127.0.0.1:9999" : b.port;

    setChipParts(chipBoardVal, [
      { text: `${b.label} ` },
      { text: b.vidpid, strong: true },
    ]);
    setChipParts(chipBaudVal, [
      { text: String(baud), strong: true },
      { text: " bps · 8N1" },
    ]);
    setChipParts(
      chipModeVal,
      virtualMode
        ? [
            { text: "Virtual TCP", strong: true },
            { text: " (127.0.0.1:9999)" },
          ]
        : [
            { text: "USB Serial", strong: true },
            { text: ` (${b.port})` },
          ]
    );
    if (simMeta) simMeta.textContent = `${activePort} · ${baud} bps`;
    if (simPortLabel) simPortLabel.textContent = `mcudeck mcp · ${b.label} (${b.vidpid})`;
  }

  document.getElementById("chip-board")?.addEventListener("click", (e) => {
    boardIdx = (boardIdx + 1) % boards.length;
    syncHeroState();
    flashChip(e.currentTarget);
    triggerUartBurst(1.1);
    appendSimLine(`# Switched board -> ${boards[boardIdx].hint} [${boards[boardIdx].vidpid}]`);
  });

  document.getElementById("chip-baud")?.addEventListener("click", (e) => {
    baudIdx = (baudIdx + 1) % bauds.length;
    syncHeroState();
    flashChip(e.currentTarget);
    triggerUartBurst(1.2);
    appendSimLine(`# Serial baud -> ${bauds[baudIdx]} bps raw 8N1`);
  });

  document.getElementById("chip-mode")?.addEventListener("click", (e) => {
    virtualMode = !virtualMode;
    syncHeroState();
    flashChip(e.currentTarget);
    triggerUartBurst(1.1);
    appendSimLine(
      virtualMode
        ? "# Transport -> Virtual TCP (tcp://127.0.0.1:9999)"
        : `# Transport -> Hardware USB (${boards[boardIdx].port})`
    );
  });

  // 8. Interactive Virtual MCU Simulator console
  const simLog = document.getElementById("sim-log");
  const simInput = document.getElementById("sim-input");
  const simStreamToggle = document.getElementById("sim-stream-toggle");
  let tick = 12;
  let payout = 124.8;
  let streaming = false;
  let timer = null;

  function updateStreamBtnLabel() {
    if (!simStreamToggle) return;
    simStreamToggle.textContent = streaming ? t("sim.pause") : t("sim.stream");
  }

  function appendSimLine(line) {
    if (!simLog) return;
    const target = simLog.querySelector("code") || simLog;
    const rows = target.textContent ? target.textContent.split("\n") : [];
    rows.push(line);
    while (rows.length > 10) rows.shift();
    target.textContent = rows.join("\n");
    simLog.scrollTop = simLog.scrollHeight;
  }

  function runSimCommand(rawCmd) {
    const cmd = (rawCmd || "").trim();
    if (!cmd) return;
    const upper = cmd.toUpperCase();
    const b = boards[boardIdx];
    const activePort = virtualMode ? "tcp://127.0.0.1:9999" : b.port.split(" ")[0];
    triggerUartBurst(1.4);
    animatePacketFlow();
    appendSimLine(`> tools/call send_serial { port: "${activePort}", data: "${cmd}" }`);
    if (upper === "PING") {
      appendSimLine(`{"isError":false,"lines":["PONG"]}`);
    } else if (upper === "STATUS") {
      appendSimLine(`{"isError":false,"lines":["OK,BOARD=${b.label.toUpperCase()},PAYOUT=${payout.toFixed(2)}m,TICKS=${tick}"]}`);
    } else if (upper === "RESET") {
      payout = 0;
      appendSimLine(`{"isError":false,"lines":["OK,PAYOUT=0.00m"]}`);
    } else {
      appendSimLine(`{"isError":false,"lines":["ECHO:${upper}"]}`);
    }
  }

  document.querySelectorAll("[data-sim-cmd]").forEach((btn) => {
    btn.addEventListener("click", () => runSimCommand(btn.getAttribute("data-sim-cmd")));
  });

  simInput?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      runSimCommand(simInput.value);
      simInput.value = "";
    }
  });

  simStreamToggle?.addEventListener("click", () => {
    streaming = !streaming;
    updateStreamBtnLabel();
    if (streaming) {
      timer = setInterval(() => {
        tick += 1;
        const speed = 0.75 + (tick % 7) * 0.04;
        payout += speed * 0.5;
        const tension = 385.0 + (tick % 11) * 4.2;
        triggerUartBurst(0.9);
        appendSimLine(
          `$MCUDECK,ENC=${payout.toFixed(2)}m,SPD=${speed.toFixed(2)}m/s,TENS=${tension.toFixed(1)}kgf,TICK=${tick}`
        );
      }, 900);
    } else if (timer) {
      clearInterval(timer);
      timer = null;
    }
  });

  syncHeroState();

  // 9. Dual-Mode Builder: AI Auto-Setup Prompt + Manual MCP Config
  const modeBtns = document.querySelectorAll("[data-builder-mode]");
  const osBtns = document.querySelectorAll("[data-builder-os]");
  const agentBtns = document.querySelectorAll("[data-mcp-agent]");
  const osGroupWrap = document.getElementById("builder-os-wrap");
  const binGroupWrap = document.getElementById("builder-bin-wrap");
  const mcpBinInput = document.getElementById("mcp-bin-path");
  const mcpPreview = document.getElementById("mcp-config-preview");
  const mcpFileHint = document.getElementById("mcp-file-hint");
  const builderCopyBtn = document.getElementById("builder-copy-btn");

  let builderMode = "prompt";
  let activeOs = "windows";
  let activeAgent = "claude";

  function buildPromptText() {
    const agentNames = { claude: "Claude Code", hermes: "Hermes Agent", antigravity: "Antigravity CLI" };
    const agentConfigsWin = {
      claude: "%USERPROFILE%\\.claude.json under mcpServers",
      hermes: "%USERPROFILE%\\.hermes\\config.yaml under mcp_servers",
      antigravity: "%USERPROFILE%\\.gemini\\config\\mcp_config.json under mcpServers",
    };
    const agentConfigsUnix = {
      claude: "~/.claude.json (or $CLAUDE_CONFIG_DIR/.claude.json) under mcpServers",
      hermes: "~/.hermes/config.yaml under mcp_servers",
      antigravity: "~/.gemini/config/mcp_config.json under mcpServers",
    };

    if (activeOs === "windows") {
      if (currentLang === "id") {
        return (
          `Tolong bantu saya install dan setup MCUDeck (https://github.com/AryaKhaslana/mcudeck) di Windows untuk ${agentNames[activeAgent]}:\n` +
          `1. Jalankan installer PowerShell \`irm https://mcudeck.vercel.app/install.ps1 | iex\` (atau unduh mcudeck-windows-x86_64.exe dari GitHub Releases ke %USERPROFILE%\\.local\\bin\\mcudeck.exe dan tambahkan ke PATH user).\n` +
          `2. Jalankan \`mcudeck doctor\` dan cek apakah ada port COM atau toolchain (arduino-cli) yang belum terpasang.\n` +
          `3. Daftarkan MCP server mcudeck (\`command: mcudeck\`, \`args: ["mcp"]\`) ke ${agentConfigsWin[activeAgent]}.\n` +
          `4. Tes cepat di background dengan \`mcudeck sim --tcp\` lalu \`mcudeck send tcp://127.0.0.1:9999 PING\` sampai keluar PONG, lalu matikan simulator dan laporkan hasilnya.`
        );
      }
      return (
        `Please install and set up MCUDeck (https://github.com/AryaKhaslana/mcudeck) on Windows for ${agentNames[activeAgent]}:\n` +
        `1. Run the Windows installer \`irm https://mcudeck.vercel.app/install.ps1 | iex\` (or download mcudeck-windows-x86_64.exe from the latest GitHub Release to %USERPROFILE%\\.local\\bin\\mcudeck.exe and add it to user PATH).\n` +
        `2. Run \`mcudeck doctor\` and report any missing COM drivers (CH340/CP2102) or toolchains (arduino-cli).\n` +
        `3. Register the mcudeck MCP server (\`command: mcudeck\`, \`args: ["mcp"]\`) in ${agentConfigsWin[activeAgent]}.\n` +
        `4. Verify with \`mcudeck sim --tcp\` and \`mcudeck send tcp://127.0.0.1:9999 PING\` until PONG returns, then stop the simulator and summarize the status.`
      );
    }

    const osStepsEn = {
      nixos: "Use `nix develop --command cargo build --release` (or `nix build`) and check if my user is in the `dialout` group in /etc/nixos/configuration.nix (ask before editing system files).",
      ubuntu: "Build with `cargo build --release` and check if my user is in the `dialout` group (show me `sudo usermod -aG dialout $USER` if missing).",
      arch: "Build with `cargo build --release` and check if my user is in the `uucp` group (show me `sudo usermod -aG uucp $USER` if missing).",
    };
    const osStepsId = {
      nixos: "Build pakai `nix develop --command cargo build --release`, lalu cek apakah user saya sudah masuk grup `dialout` di /etc/nixos/configuration.nix (tanya dulu sebelum ubah file sistem).",
      ubuntu: "Build pakai `cargo build --release`, lalu cek apakah user saya sudah masuk grup `dialout` (kasih perintah `sudo usermod -aG dialout $USER` kalau belum).",
      arch: "Build pakai `cargo build --release`, lalu cek apakah user saya sudah masuk grup `uucp` (kasih perintah `sudo usermod -aG uucp $USER` kalau belum).",
    };

    if (currentLang === "id") {
      return (
        `Tolong bantu saya install dan setup MCUDeck (https://github.com/AryaKhaslana/mcudeck) untuk ${agentNames[activeAgent]}:\n` +
        `1. Clone repo mcudeck dan build binary release. ${osStepsId[activeOs]}\n` +
        `2. Buat symlink binary target/release/mcudeck ke ~/.local/bin/mcudeck.\n` +
        `3. Jalankan \`mcudeck doctor\` dan jelaskan singkat kalau ada izin serial yang masih kurang.\n` +
        `4. Daftarkan MCP server mcudeck (\`command: ~/.local/bin/mcudeck\`, \`args: ["mcp"]\`) ke ${agentConfigsUnix[activeAgent]}.\n` +
        `5. Tes cepat dengan \`mcudeck sim --tcp\` + \`mcudeck send tcp://127.0.0.1:9999 PING\` sampai keluar PONG, lalu laporkan hasilnya.`
      );
    }

    return (
      `Please install and set up MCUDeck (https://github.com/AryaKhaslana/mcudeck) for ${agentNames[activeAgent]}:\n` +
      `1. Clone the repository and build the release binary. ${osStepsEn[activeOs]}\n` +
      `2. Symlink target/release/mcudeck to ~/.local/bin/mcudeck.\n` +
      `3. Run \`mcudeck doctor\` and tell me clearly if any serial permission or toolchain is missing.\n` +
      `4. Register the mcudeck MCP server (\`command: ~/.local/bin/mcudeck\`, \`args: ["mcp"]\`) in ${agentConfigsUnix[activeAgent]}.\n` +
      `5. Verify with \`mcudeck sim --tcp\` and \`mcudeck send tcp://127.0.0.1:9999 PING\` until PONG returns, then summarize the status.`
    );
  }

  function renderBuilder() {
    if (!mcpPreview) return;

    if (osGroupWrap) osGroupWrap.hidden = builderMode !== "prompt";
    if (binGroupWrap) binGroupWrap.hidden = builderMode !== "config";

    if (builderCopyBtn) {
      const k = builderMode === "prompt" ? "cta.copy.prompt" : "cta.copy.config";
      builderCopyBtn.setAttribute("data-i18n", k);
      builderCopyBtn.textContent = t(k);
    }

    if (builderMode === "prompt") {
      if (mcpFileHint) {
        mcpFileHint.textContent =
          currentLang === "id"
            ? "Paste prompt ini ke chat AI kamu, lalu biarkan AI mengerjakan semuanya:"
            : "Paste this prompt into your AI chat and let it set everything up:";
      }
      mcpPreview.textContent = buildPromptText();
      return;
    }

    const bin = (mcpBinInput?.value || "mcudeck").trim() || "mcudeck";
    if (activeAgent === "hermes") {
      if (mcpFileHint) {
        mcpFileHint.textContent =
          currentLang === "id"
            ? "Tempel ke ~/.hermes/config.yaml"
            : "Add to ~/.hermes/config.yaml";
      }
      mcpPreview.textContent = `mcp_servers:\n  mcudeck:\n    command: ${bin}\n    args:\n      - mcp`;
    } else if (activeAgent === "antigravity") {
      if (mcpFileHint) {
        mcpFileHint.textContent =
          currentLang === "id"
            ? "Tempel ke ~/.gemini/config/mcp_config.json"
            : "Add to ~/.gemini/config/mcp_config.json";
      }
      mcpPreview.textContent = JSON.stringify(
        { mcpServers: { mcudeck: { command: bin, args: ["mcp"] } } },
        null,
        2
      );
    } else {
      if (mcpFileHint) {
        mcpFileHint.textContent =
          currentLang === "id"
            ? "Tempel ke ~/.claude.json (Windows: %USERPROFILE%\\.claude.json)"
            : "Add to ~/.claude.json (Windows: %USERPROFILE%\\.claude.json)";
      }
      mcpPreview.textContent = JSON.stringify(
        { mcpServers: { mcudeck: { command: bin, args: ["mcp"] } } },
        null,
        2
      );
    }
  }

  modeBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      builderMode = btn.getAttribute("data-builder-mode") || "prompt";
      modeBtns.forEach((b) => b.classList.toggle("active", b === btn));
      renderBuilder();
    });
  });

  osBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      activeOs = btn.getAttribute("data-builder-os") || "windows";
      osBtns.forEach((b) => b.classList.toggle("active", b === btn));
      renderBuilder();
    });
  });

  agentBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      activeAgent = btn.getAttribute("data-mcp-agent") || "claude";
      agentBtns.forEach((b) => b.classList.toggle("active", b === btn));
      renderBuilder();
    });
  });

  mcpBinInput?.addEventListener("input", renderBuilder);

  // 10. Footer local time (WIB / Sidoarjo)
  const timeEl = document.getElementById("local-time");
  if (timeEl) {
    const updateClock = () => {
      try {
        timeEl.textContent =
          new Intl.DateTimeFormat("en-GB", {
            timeZone: "Asia/Jakarta",
            hour: "2-digit",
            minute: "2-digit",
            hour12: false,
          }).format(new Date()) + " WIB";
      } catch {
        timeEl.textContent = "WIB";
      }
    };
    updateClock();
    setInterval(updateClock, 30000);
  }

  // Initialize language & dynamic builders
  applyLanguage(currentLang);
})();
