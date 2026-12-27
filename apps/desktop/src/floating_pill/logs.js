(() => {
  'use strict';

  const logList = document.getElementById('logList');
  const statsEl = document.getElementById('stats');
  const liveDot = document.getElementById('liveDot');
  const levelSel = document.getElementById('levelSel');
  const toggleBtn = document.getElementById('toggleBtn');
  const pauseBtn = document.getElementById('pauseBtn');
  const copyBtn = document.getElementById('copyBtn');
  const clearBtn = document.getElementById('clearBtn');

  let enabled = true;
  let paused = false;
  let lastId = 0;
  let allEntries = [];

  function fmtTime(ms) {
    const d = new Date(ms || 0);
    return d.toLocaleTimeString([], { hour12: false });
  }

  function fmtBytes(n) {
    if (n < 1024) return `${n} B`;
    return `${(n / 1024).toFixed(1)} KB`;
  }

  function updateHeader(snap) {
    enabled = !!snap.enabled;
    if (liveDot) liveDot.classList.toggle('on', enabled && !paused);
    if (toggleBtn) {
      toggleBtn.textContent = enabled ? 'Logging: ON' : 'Logging: OFF';
      toggleBtn.classList.toggle('on', enabled);
    }
    if (statsEl) {
      statsEl.textContent = `${snap.count} / ${snap.capacity} · ${fmtBytes(snap.approx_bytes || 0)} RAM · 0 B disk`;
    }
  }

  function renderEntries(replace) {
    if (!logList) return;
    if (replace) logList.innerHTML = '';
    if (allEntries.length === 0) {
      logList.innerHTML = `<div class="empty">${enabled ? 'No log entries yet.' : 'Logging is turned OFF (zero CPU/RAM overhead).'}</div>`;
      return;
    }
    if (replace) {
      for (const e of allEntries) logList.appendChild(makeRow(e));
    }
    logList.scrollTop = logList.scrollHeight;
  }

  function makeRow(e) {
    const row = document.createElement('div');
    row.className = 'row';
    const ts = document.createElement('span');
    ts.className = 'ts';
    ts.textContent = fmtTime(e.ts_ms);
    const lvl = document.createElement('span');
    lvl.className = `lvl lvl-${e.level}`;
    lvl.textContent = e.level;
    const msg = document.createElement('span');
    const tgt = document.createElement('span');
    tgt.className = 'target';
    tgt.textContent = `[${e.target}]`;
    msg.appendChild(tgt);
    msg.appendChild(document.createTextNode(e.message));
    row.appendChild(ts);
    row.appendChild(lvl);
    row.appendChild(msg);
    return row;
  }

  function fetchLogs(reset) {
    if (reset) {
      lastId = 0;
      allEntries = [];
    }
    const level = levelSel ? levelSel.value : 'info';
    return fetch(`/api/logs?level=${encodeURIComponent(level)}&since=${lastId}`)
      .then((r) => (r.ok ? r.json() : null))
      .then((snap) => {
        if (!snap) return;
        updateHeader(snap);
        if (reset) {
          allEntries = snap.entries || [];
          lastId = snap.last_id || 0;
          renderEntries(true);
        } else if (Array.isArray(snap.entries) && snap.entries.length > 0) {
          if (allEntries.length === 0 && logList) logList.innerHTML = '';
          for (const e of snap.entries) {
            allEntries.push(e);
            if (logList) logList.appendChild(makeRow(e));
          }
          while (allEntries.length > (snap.capacity || 200)) {
            allEntries.shift();
            if (logList && logList.firstChild) logList.removeChild(logList.firstChild);
          }
          lastId = snap.last_id || lastId;
          if (logList) logList.scrollTop = logList.scrollHeight;
        }
      })
      .catch(() => {});
  }

  if (levelSel) levelSel.addEventListener('change', () => void fetchLogs(true));

  if (toggleBtn) {
    toggleBtn.addEventListener('click', () => {
      void fetch('/api/logs/toggle', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ enabled: !enabled }),
      }).then(() => fetchLogs(true));
    });
  }

  if (pauseBtn) {
    pauseBtn.addEventListener('click', () => {
      paused = !paused;
      pauseBtn.textContent = paused ? 'Resume' : 'Pause';
      if (liveDot) liveDot.classList.toggle('on', enabled && !paused);
    });
  }

  if (copyBtn) {
    copyBtn.addEventListener('click', () => {
      const txt = allEntries
        .map((e) => `${fmtTime(e.ts_ms)} ${e.level.toUpperCase()} [${e.target}] ${e.message}`)
        .join('\n');
      if (navigator.clipboard && txt) {
        void navigator.clipboard.writeText(txt).then(() => {
          copyBtn.textContent = 'Copied!';
          setTimeout(() => {
            copyBtn.textContent = 'Copy';
          }, 1200);
        });
      }
    });
  }

  if (clearBtn) {
    clearBtn.addEventListener('click', () => {
      void fetch('/api/logs/clear', { method: 'POST' }).then(() => fetchLogs(true));
    });
  }

  const providersBtn = document.getElementById('providersBtn');
  if (providersBtn) {
    providersBtn.addEventListener('click', () => {
      void fetch('/api/open-providers', { method: 'POST' });
    });
  }

  const restartBtn = document.getElementById('restartBtn');
  if (restartBtn) {
    restartBtn.addEventListener('click', () => {
      void fetch('/api/restart', { method: 'POST' });
    });
  }

  void fetchLogs(true);
  setInterval(() => {
    if (!paused && document.visibilityState === 'visible') {
      void fetchLogs(false);
    }
  }, 1000);
})();
