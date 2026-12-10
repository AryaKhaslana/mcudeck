(() => {
  const DICT = window.MCUDECK_I18N || { en: {}, id: {} };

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

  function applyLanguage(lang) {
    currentLang = lang === "id" ? "id" : "en";
    localStorage.setItem("mcudeck_lang", currentLang);
    document.documentElement.lang = currentLang;

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      if (key) el.textContent = t(key);
    });

    document.querySelectorAll("[data-i18n-html]").forEach((el) => {
      const key = el.getAttribute("data-i18n-html");
      if (key) el.innerHTML = t(key);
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

  // 1. Scroll reveal observer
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

  // 2. Copy buttons across all pages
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

  // 3. Hero live control chips (Board / Baud / Transport)
  const boards = [
    { label: "ESP32-S3", vidpid: "303a:1001", port: "/dev/ttyACM0", hint: "Espressif Native USB JTAG/Serial" },
    { label: "WCH CH340", vidpid: "1a86:7523", port: "/dev/ttyUSB0", hint: "WCH CH340 (ESP32 / Arduino clone)" },
    { label: "CP2102", vidpid: "10c4:ea60", port: "/dev/ttyUSB0", hint: "Silicon Labs CP2102/CP2104" },
    { label: "Arduino Uno", vidpid: "2341:0043", port: "/dev/ttyACM0", hint: "Arduino Uno" },
    { label: "RP2040 Pico", vidpid: "2e8a:0005", port: "/dev/ttyACM0", hint: "Raspberry Pi Pico (RP2040)" },
  ];
  const bauds = [115200, 9600, 57600, 921600];
  let boardIdx = 0;
  let baudIdx = 0;
  let virtualMode = true;

  const chipBoardVal = document.getElementById("chip-board-val");
  const chipBaudVal = document.getElementById("chip-baud-val");
  const chipModeVal = document.getElementById("chip-mode-val");
  const simMeta = document.getElementById("sim-meta");
  const simPortLabel = document.getElementById("sim-port-label");

  function syncHeroState() {
    const b = boards[boardIdx];
    const baud = bauds[baudIdx];
    const activePort = virtualMode ? "/dev/pts/6" : b.port;

    if (chipBoardVal) chipBoardVal.innerHTML = `${b.label} <strong>${b.vidpid}</strong>`;
    if (chipBaudVal) chipBaudVal.innerHTML = `<strong>${baud}</strong> bps · 8N1`;
    if (chipModeVal) chipModeVal.innerHTML = virtualMode ? `<strong>Virtual PTY</strong> (/dev/pts/6)` : `<strong>USB Serial</strong> (${b.port})`;
    if (simMeta) simMeta.textContent = `${activePort} · ${baud} bps`;
    if (simPortLabel) simPortLabel.textContent = `mcudeck mcp · ${b.label} (${b.vidpid})`;
  }

  document.getElementById("chip-board")?.addEventListener("click", () => {
    boardIdx = (boardIdx + 1) % boards.length;
    syncHeroState();
    appendSimLine(`# Switched board -> ${boards[boardIdx].hint} [${boards[boardIdx].vidpid}]`);
  });

  document.getElementById("chip-baud")?.addEventListener("click", () => {
    baudIdx = (baudIdx + 1) % bauds.length;
    syncHeroState();
    appendSimLine(`# termios baud -> ${bauds[baudIdx]} bps raw 8N1`);
  });

  document.getElementById("chip-mode")?.addEventListener("click", () => {
    virtualMode = !virtualMode;
    syncHeroState();
    appendSimLine(
      virtualMode
        ? "# Transport -> Virtual PTY (/dev/pts/6) via posix_openpt"
        : `# Transport -> Hardware USB (${boards[boardIdx].port})`
    );
  });

  // 4. Interactive Virtual MCU Simulator console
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
    const activePort = virtualMode ? "/dev/pts/6" : b.port;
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

  // 5. Dual-Mode Builder: AI Auto-Setup Prompt + Manual MCP Config
  const modeBtns = document.querySelectorAll("[data-builder-mode]");
  const osBtns = document.querySelectorAll("[data-builder-os]");
  const agentBtns = document.querySelectorAll("[data-mcp-agent]");
  const osGroupWrap = document.getElementById("builder-os-wrap");
  const binGroupWrap = document.getElementById("builder-bin-wrap");
  const mcpBinInput = document.getElementById("mcp-bin-path");
  const mcpPreview = document.getElementById("mcp-config-preview");
  const mcpFileHint = document.getElementById("mcp-file-hint");
  const builderCopyBtn = document.getElementById("builder-copy-btn");

  let builderMode = "prompt"; // default to novice-friendly AI Auto-Setup Prompt!
  let activeOs = "nixos";
  let activeAgent = "claude";

  function buildPromptText() {
    const agentNames = { claude: "Claude Code", hermes: "Hermes Agent", antigravity: "Antigravity CLI" };
    const agentConfigs = {
      claude: "~/.claude.json (or $CLAUDE_CONFIG_DIR/.claude.json) under mcpServers",
      hermes: "~/.hermes/config.yaml under mcp_servers",
      antigravity: "~/.gemini/config/mcp_config.json under mcpServers",
    };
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
        `4. Daftarkan MCP server mcudeck (\`command: ~/.local/bin/mcudeck\`, \`args: ["mcp"]\`) ke ${agentConfigs[activeAgent]}.\n` +
        `5. Tes cepat dengan \`mcudeck sim\` + \`mcudeck send <pts> PING\` sampai keluar PONG, lalu laporkan hasilnya.`
      );
    }

    return (
      `Please install and set up MCUDeck (https://github.com/AryaKhaslana/mcudeck) for ${agentNames[activeAgent]}:\n` +
      `1. Clone the repository and build the release binary. ${osStepsEn[activeOs]}\n` +
      `2. Symlink target/release/mcudeck to ~/.local/bin/mcudeck.\n` +
      `3. Run \`mcudeck doctor\` and tell me clearly if any serial permission or toolchain is missing.\n` +
      `4. Register the mcudeck MCP server (\`command: ~/.local/bin/mcudeck\`, \`args: ["mcp"]\`) in ${agentConfigs[activeAgent]}.\n` +
      `5. Verify with \`mcudeck sim\` and \`mcudeck send <pts> PING\` until PONG returns, then summarize the status.`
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
            ? "Tempel ke ~/.claude.json (atau $CLAUDE_CONFIG_DIR/.claude.json)"
            : "Add to ~/.claude.json (or $CLAUDE_CONFIG_DIR/.claude.json)";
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
      activeOs = btn.getAttribute("data-builder-os") || "nixos";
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

  // 6. Footer local time (WIB / Sidoarjo)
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
