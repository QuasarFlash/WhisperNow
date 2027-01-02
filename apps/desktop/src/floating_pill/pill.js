(() => {
  'use strict';

  const root = document.getElementById('root');
  const statusText = document.getElementById('statusText');
  const elapsedText = document.getElementById('elapsedText');
  const meter = document.getElementById('meter');
  const bars = meter ? Array.from(meter.querySelectorAll('rect')) : [];
  const toggleBtn = document.getElementById('toggleBtn');
  const gripBtn = document.getElementById('gripBtn');
  const skyBtn = document.getElementById('skyBtn');
  const cancelBtn = document.getElementById('cancelBtn');
  const menuBtn = document.getElementById('menuBtn');
  const menuPanel = document.getElementById('menuPanel');
  const badgeClick = document.getElementById('badgeClick');
  const badgeIdle = document.getElementById('badgeIdle');
  const badgeSingle = document.getElementById('badgeSingle');
  const badgeSky = document.getElementById('badgeSky');
  const badgeLog = document.getElementById('badgeLog');
  const sizeButtons = Array.from(document.querySelectorAll('[data-size]'));

  let state = {
    phase: 'idle',
    status: 'Click to talk',
    size: 'medium',
    click_to_toggle: true,
    show_when_idle: true,
    hide_default_bar: true,
    logging_enabled: true,
    sky_mode: false,
    can_cancel: false,
    menu_open: false,
  };
  let levels = new Array(bars.length).fill(0);
  let lastSession = null;

  function post(path, body) {
    return fetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: body ? JSON.stringify(body) : '{}',
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((next) => {
        if (next && next.phase) render(next);
      })
      .catch(() => {});
  }

  function send(path, body) {
    void post(path, body);
  }

  function formatElapsed(ms) {
    const sec = Math.max(0, Math.floor((ms || 0) / 1000));
    const m = Math.floor(sec / 60);
    const s = String(sec % 60).padStart(2, '0');
    return `${m}:${s}`;
  }

  function render(next) {
    state = next;
    const size = next.size || 'medium';
    const phase = next.phase || 'idle';
    root.className = `wrap size-${size} phase-${phase}`;

    if (statusText) {
      if (phase === 'idle' && next.sky_mode) {
        statusText.textContent = 'Sky Mode';
      } else if (phase === 'idle' && !next.click_to_toggle) {
        statusText.textContent = 'Ready';
      } else {
        statusText.textContent = next.status || 'Click to talk';
      }
    }
    if (skyBtn) {
      skyBtn.classList.toggle('on', !!next.sky_mode);
      skyBtn.title = next.sky_mode
        ? 'Sky Mode ON: every command goes to SkyCUA (click to turn OFF)'
        : "Sky Mode OFF: say 'Hey Sky, ...' anytime or click to route all speech to SkyCUA";
    }
    if (toggleBtn) {
      toggleBtn.title =
        phase === 'listening'
          ? 'Click to stop & transcribe (drag to move)'
          : next.click_to_toggle
            ? 'Click to start dictation (drag to move)'
            : 'Click-to-talk disabled (enable in menu)';
    }
    if (cancelBtn) {
      cancelBtn.classList.toggle('hidden', !next.can_cancel);
    }
    if (menuPanel) {
      menuPanel.classList.toggle('hidden', !next.menu_open);
    }
    if (next.session !== lastSession) {
      lastSession = next.session || null;
      levels = new Array(bars.length).fill(0);
      if (elapsedText && phase !== 'listening') elapsedText.textContent = '';
    }
    for (const btn of sizeButtons) {
      btn.classList.toggle('active', btn.dataset.size === size);
    }
    if (badgeClick) {
      badgeClick.textContent = next.click_to_toggle ? 'ON' : 'OFF';
      badgeClick.classList.toggle('on', !!next.click_to_toggle);
    }
    if (badgeIdle) {
      badgeIdle.textContent = next.show_when_idle ? 'ON' : 'OFF';
      badgeIdle.classList.toggle('on', !!next.show_when_idle);
    }
    if (badgeSingle) {
      badgeSingle.textContent = next.hide_default_bar ? 'ON' : 'OFF';
      badgeSingle.classList.toggle('on', !!next.hide_default_bar);
    }
    if (badgeSky) {
      badgeSky.textContent = next.sky_mode ? 'ON' : 'OFF';
      badgeSky.classList.toggle('on', !!next.sky_mode);
    }
    if (badgeLog) {
      badgeLog.textContent = next.logging_enabled ? 'ON' : 'OFF';
      badgeLog.classList.toggle('on', !!next.logging_enabled);
    }
  }

  function renderLevel(level) {
    if (!bars.length || !level) return;
    const rms = Math.max(1e-6, Math.min(1, Number(level.rms) || 0));
    const db = 20 * Math.log10(rms);
    const activity = Math.max(0, Math.min(1, (db + 45) / 40));
    const prev = levels[levels.length - 1] || 0;
    const weight = activity > prev ? 0.8 : 0.6;
    levels.shift();
    levels.push(prev + (activity - prev) * weight);

    for (let i = 0; i < bars.length; i++) {
      const h = 3 + 14 * levels[i];
      const y = (18 - h) / 2;
      bars[i].setAttribute('height', h.toFixed(2));
      bars[i].setAttribute('y', y.toFixed(2));
    }
    if (elapsedText && state.phase === 'listening') {
      elapsedText.textContent = formatElapsed(level.elapsed_ms);
    }
  }

  // One-click Sky Mode toggle (wired ONCE at top level — never inside render!).
  if (skyBtn) {
    skyBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      send('/api/options', { sky_mode: !state.sky_mode });
    });
  }

  // Grip always drags immediately.
  if (gripBtn) {
    gripBtn.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      send('/api/drag');
    });
  }

  // Main button: click (<5px move) = Start/Stop toggle; drag (>=5px) = move pill anywhere.
  if (toggleBtn) {
    let downX = 0;
    let downY = 0;
    let dragged = false;
    let tracking = false;

    toggleBtn.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      tracking = true;
      dragged = false;
      downX = e.screenX;
      downY = e.screenY;
    });

    window.addEventListener('pointermove', (e) => {
      if (!tracking || dragged) return;
      const dist = Math.hypot(e.screenX - downX, e.screenY - downY);
      if (dist >= 5) {
        dragged = true;
        tracking = false;
        send('/api/drag');
      }
    });

    window.addEventListener('pointerup', () => {
      tracking = false;
    });

    toggleBtn.addEventListener('click', (e) => {
      if (dragged) {
        e.preventDefault();
        dragged = false;
        return;
      }
      send('/api/toggle');
    });
  }

  if (skyBtn) {
    skyBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      send('/api/options', { sky_mode: !state.sky_mode });
    });
  }

  if (cancelBtn) {
    cancelBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      send('/api/cancel');
    });
  }

  if (menuBtn) {
    menuBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      send('/api/menu', { open: !state.menu_open });
    });
  }

  document.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    send('/api/menu', { open: !state.menu_open });
  });

  for (const btn of sizeButtons) {
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      send('/api/size', { size: btn.dataset.size });
    });
  }

  const optClick = document.getElementById('optClick');
  if (optClick) {
    optClick.addEventListener('click', () => {
      send('/api/options', { click_to_toggle: !state.click_to_toggle });
    });
  }

  const optIdle = document.getElementById('optIdle');
  if (optIdle) {
    optIdle.addEventListener('click', () => {
      send('/api/options', { show_when_idle: !state.show_when_idle });
    });
  }

  const optSingle = document.getElementById('optSingle');
  if (optSingle) {
    optSingle.addEventListener('click', () => {
      send('/api/options', { hide_default_bar: !state.hide_default_bar });
    });
  }

  const optSky = document.getElementById('optSky');
  if (optSky) {
    optSky.addEventListener('click', () => {
      send('/api/options', { sky_mode: !state.sky_mode });
    });
  }

  const optLog = document.getElementById('optLog');
  if (optLog) {
    optLog.addEventListener('click', () => {
      send('/api/options', { logging_enabled: !state.logging_enabled });
    });
  }

  const actReset = document.getElementById('actReset');
  if (actReset) actReset.addEventListener('click', () => send('/api/reset-position'));

  const actProviders = document.getElementById('actProviders');
  if (actProviders) {
    actProviders.addEventListener('click', () => {
      void post('/api/menu', { open: false }).then(() => post('/api/open-providers'));
    });
  }

  const actLogs = document.getElementById('actLogs');
  if (actLogs) {
    actLogs.addEventListener('click', () => {
      void post('/api/menu', { open: false }).then(() => post('/api/open-logs'));
    });
  }

  const actRestart = document.getElementById('actRestart');
  if (actRestart) actRestart.addEventListener('click', () => send('/api/restart'));

  const actSettings = document.getElementById('actSettings');
  if (actSettings) {
    actSettings.addEventListener('click', () => {
      void post('/api/menu', { open: false }).then(() => post('/api/open-settings'));
    });
  }

  const actHide = document.getElementById('actHide');
  if (actHide) actHide.addEventListener('click', () => send('/api/hide'));

  window.__wnPill = {
    onState: render,
    onLevel: renderLevel,
  };

  fetch('/api/state')
    .then((r) => (r.ok ? r.json() : null))
    .then((s) => {
      if (s && s.phase) render(s);
    })
    .catch(() => {});
})();
