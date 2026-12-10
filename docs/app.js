(() => {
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
      { threshold: 0.12 }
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
        btn.textContent = "Copied";
        setTimeout(() => {
          btn.textContent = orig;
        }, 1400);
      } catch {
        btn.textContent = "Select text";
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
    appendSimLine(`# Switched board profile -> ${boards[boardIdx].hint} [${boards[boardIdx].vidpid}]`);
  });

  document.getElementById("chip-baud")?.addEventListener("click", () => {
    baudIdx = (baudIdx + 1) % bauds.length;
    syncHeroState();
    appendSimLine(`# termios configured -> ${bauds[baudIdx]} baud raw 8N1`);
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

  // 4. Interactive Virtual MCU Simulator console (landing + commands page)
  const simLog = document.getElementById("sim-log");
  const simInput = document.getElementById("sim-input");
  const simStreamToggle = document.getElementById("sim-stream-toggle");
  let tick = 12;
  let payout = 124.8;
  let streaming = false;
  let timer = null;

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
    simStreamToggle.textContent = streaming ? "Pause stream" : "Stream sensor";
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

  // 5. Interactive MCP Config Builder (CTA dialog + Agents page)
  const mcpAgentBtns = document.querySelectorAll("[data-mcp-agent]");
  const mcpBinInput = document.getElementById("mcp-bin-path");
  const mcpPreview = document.getElementById("mcp-config-preview");
  const mcpFileHint = document.getElementById("mcp-file-hint");
  let activeAgent = "claude";

  function renderMcpSnippet() {
    if (!mcpPreview) return;
    const bin = (mcpBinInput?.value || "mcudeck").trim() || "mcudeck";
    if (activeAgent === "hermes") {
      if (mcpFileHint) mcpFileHint.textContent = "Add to ~/.hermes/config.yaml";
      mcpPreview.textContent = `mcp_servers:\n  mcudeck:\n    command: ${bin}\n    args:\n      - mcp`;
    } else if (activeAgent === "antigravity") {
      if (mcpFileHint) mcpFileHint.textContent = "Add to ~/.gemini/config/mcp_config.json";
      mcpPreview.textContent = JSON.stringify(
        { mcpServers: { mcudeck: { command: bin, args: ["mcp"] } } },
        null,
        2
      );
    } else {
      if (mcpFileHint) mcpFileHint.textContent = "Add to ~/.claude.json (or $CLAUDE_CONFIG_DIR/.claude.json)";
      mcpPreview.textContent = JSON.stringify(
        { mcpServers: { mcudeck: { command: bin, args: ["mcp"] } } },
        null,
        2
      );
    }
  }

  mcpAgentBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      activeAgent = btn.getAttribute("data-mcp-agent") || "claude";
      mcpAgentBtns.forEach((b) => b.classList.toggle("active", b === btn));
      renderMcpSnippet();
    });
  });

  mcpBinInput?.addEventListener("input", renderMcpSnippet);
  renderMcpSnippet();

  // 6. Footer local time (WIB / Sidoarjo)
  const timeEl = document.getElementById("local-time");
  if (timeEl) {
    const updateClock = () => {
      try {
        timeEl.textContent = new Intl.DateTimeFormat("en-GB", {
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
})();
