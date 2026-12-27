(() => {
  'use strict';

  const activeMeta = document.getElementById('activeMeta');
  const modeToggleBtn = document.getElementById('modeToggleBtn');
  const statusBanner = document.getElementById('statusBanner');
  const providerList = document.getElementById('providerList');
  const provForm = document.getElementById('provForm');
  const formTitle = document.getElementById('formTitle');
  const importModal = document.getElementById('importModal');
  const importFile = document.getElementById('importFile');
  const importText = document.getElementById('importText');

  const fId = document.getElementById('fId');
  const fName = document.getElementById('fName');
  const fKind = document.getElementById('fKind');
  const fBase = document.getElementById('fBase');
  const fFallback = document.getElementById('fFallback');
  const fDefault = document.getElementById('fDefault');
  const fModels = document.getElementById('fModels');
  const fKey = document.getElementById('fKey');

  let catalog = { use_for_cleanup: false, active_provider_id: '', active_model: '', providers: [] };

  function showStatus(text, cls) {
    if (!statusBanner) return;
    statusBanner.textContent = text;
    statusBanner.className = `status ${cls || ''}`.trim();
  }

  function clearForm() {
    fId.value = '';
    fName.value = '';
    fKind.value = 'openai-compat';
    fBase.value = '';
    fFallback.value = '';
    fDefault.value = '';
    fModels.value = '';
    fKey.value = '';
    formTitle.textContent = 'Add New Provider';
  }

  function loadIntoForm(p) {
    fId.value = p.id;
    fName.value = p.name;
    fKind.value = p.kind;
    fBase.value = p.base_url;
    fFallback.value = p.fallback_url || '';
    fDefault.value = p.default_model || '';
    fModels.value = (p.models || []).join(', ');
    fKey.value = '';
    formTitle.textContent = `Edit Provider: ${p.name}`;
  }

  function postJson(path, body) {
    return fetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body || {}),
    }).then((r) => r.json().then((data) => ({ ok: r.ok, data })));
  }

  function render() {
    if (activeMeta) {
      const modeLabel = catalog.use_for_cleanup ? 'Cleanup routing: CUSTOM' : 'Cleanup routing: BUILT-IN';
      activeMeta.textContent = `${modeLabel} · Active: ${catalog.active_provider_id || 'none'} · ${catalog.active_model || 'none'}`;
    }
    if (modeToggleBtn) {
      modeToggleBtn.textContent = catalog.use_for_cleanup ? 'Route Cleanup: ON' : 'Route Cleanup: OFF';
      modeToggleBtn.className = catalog.use_for_cleanup ? 'btn active' : 'btn';
    }
    if (!providerList) return;
    providerList.innerHTML = '';
    for (const p of catalog.providers || []) {
      const card = document.createElement('div');
      card.className = `card${p.active ? ' active' : ''}`;

      const top = document.createElement('div');
      top.className = 'card-top';
      const nameEl = document.createElement('div');
      nameEl.className = 'card-name';
      nameEl.textContent = p.name;
      const tag = document.createElement('span');
      tag.className = 'card-tag';
      tag.textContent = p.has_api_key ? `${p.kind} · key saved` : p.kind;
      top.appendChild(nameEl);
      top.appendChild(tag);

      const urlEl = document.createElement('div');
      urlEl.className = 'card-url';
      urlEl.textContent = p.fallback_url ? `${p.base_url} (fallback: ${p.fallback_url})` : p.base_url;

      const actions = document.createElement('div');
      actions.className = 'card-actions';

      const sel = document.createElement('select');
      sel.className = 'model-sel';
      sel.setAttribute('aria-label', `Select model for ${p.name}`);
      const list = p.models && p.models.length ? p.models : [p.default_model].filter(Boolean);
      for (const m of list) {
        const opt = document.createElement('option');
        opt.value = m;
        opt.textContent = m;
        if ((p.active && m === catalog.active_model) || (!p.active && m === p.default_model)) {
          opt.selected = true;
        }
        sel.appendChild(opt);
      }

      const useBtn = document.createElement('button');
      useBtn.type = 'button';
      useBtn.className = `btn${p.active ? ' active' : ''}`;
      useBtn.textContent = p.active ? 'Active' : 'Use';
      useBtn.addEventListener('click', () => {
        void postJson('/api/providers/activate', { id: p.id, model: sel.value || p.default_model })
          .then(({ ok, data }) => {
            if (ok) {
              catalog = data;
              showStatus(`Activated ${p.name} · ${sel.value || p.default_model}`, 'ok');
              render();
            } else {
              showStatus(data.error || 'Could not activate provider', 'err');
            }
          });
      });

      const testBtn = document.createElement('button');
      testBtn.type = 'button';
      testBtn.className = 'btn';
      testBtn.textContent = 'Test';
      testBtn.addEventListener('click', () => {
        showStatus(`Testing ${p.name}...`, '');
        void postJson('/api/providers/test', { id: p.id })
          .then(({ ok, data }) => {
            if (ok && data.ok) {
              showStatus(`${p.name}: ${data.detail}`, 'ok');
              void refresh();
            } else {
              showStatus(`${p.name}: ${data.detail || data.error || 'Unreachable'}`, 'err');
            }
          });
      });

      const editBtn = document.createElement('button');
      editBtn.type = 'button';
      editBtn.className = 'btn';
      editBtn.textContent = 'Edit';
      editBtn.addEventListener('click', () => loadIntoForm(p));

      const delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'btn danger';
      delBtn.textContent = 'Del';
      delBtn.addEventListener('click', () => {
        void postJson('/api/providers/delete', { id: p.id })
          .then(({ ok, data }) => {
            if (ok) {
              catalog = data;
              showStatus(`Removed ${p.name}`, 'ok');
              render();
            } else {
              showStatus(data.error || 'Cannot delete provider', 'err');
            }
          });
      });

      actions.appendChild(sel);
      actions.appendChild(useBtn);
      actions.appendChild(testBtn);
      actions.appendChild(editBtn);
      actions.appendChild(delBtn);

      card.appendChild(top);
      card.appendChild(urlEl);
      card.appendChild(actions);
      providerList.appendChild(card);
    }
  }

  function refresh() {
    return fetch('/api/providers')
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (data && Array.isArray(data.providers)) {
          catalog = data;
          render();
        }
      })
      .catch(() => {});
  }

  if (provForm) {
    provForm.addEventListener('submit', (e) => {
      e.preventDefault();
      const models = fModels.value
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const body = {
        id: fId.value.trim(),
        name: fName.value.trim(),
        kind: fKind.value,
        base_url: fBase.value.trim(),
        fallback_url: fFallback.value.trim(),
        default_model: fDefault.value.trim(),
        models,
        api_key: fKey.value.trim(),
        enabled: true,
      };
      void postJson('/api/providers/save', body).then(({ ok, data }) => {
        if (ok) {
          catalog = data;
          showStatus(`Saved provider "${body.name}"`, 'ok');
          clearForm();
          render();
        } else {
          showStatus(data.error || 'Invalid provider settings', 'err');
        }
      });
    });
  }

  document.getElementById('resetFormBtn')?.addEventListener('click', clearForm);

  modeToggleBtn?.addEventListener('click', () => {
    void postJson('/api/providers/mode', { enabled: !catalog.use_for_cleanup }).then(({ ok, data }) => {
      if (ok) {
        catalog = data;
        showStatus(
          catalog.use_for_cleanup
            ? 'AI cleanup will now route through the active custom provider (turn on "Use AI cleanup" in Settings).'
            : 'AI cleanup restored to built-in WhisperNow providers.',
          'ok'
        );
        render();
      } else {
        showStatus(data.error || 'Could not update cleanup mode', 'err');
      }
    });
  });

  document.getElementById('presetsBtn')?.addEventListener('click', () => {
    void postJson('/api/providers/presets', {}).then(({ ok, data }) => {
      if (ok) {
        catalog = data;
        showStatus('Restored missing default presets (RBdebian Llama Router, LiteLLM, Bifrost, Ollama, LM Studio, OpenRouter).', 'ok');
        render();
      } else {
        showStatus(data.error || 'Could not restore presets', 'err');
      }
    });
  });

  document.getElementById('downloadBtn')?.addEventListener('click', () => {
    void fetch('/api/providers/export')
      .then((r) => r.text())
      .then((txt) => {
        const blob = new Blob([txt], { type: 'application/json' });
        const url = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = url;
        link.download = 'custom_providers.json';
        document.body.appendChild(link);
        link.click();
        link.remove();
        URL.revokeObjectURL(url);
        showStatus('Downloaded redacted custom_providers.json', 'ok');
      });
  });

  document.getElementById('exportBtn')?.addEventListener('click', () => {
    void fetch('/api/providers/export')
      .then((r) => r.text())
      .then((txt) => {
        if (navigator.clipboard) {
          void navigator.clipboard.writeText(txt).then(() => {
            showStatus('Copied redacted custom_providers.json to clipboard', 'ok');
          });
        }
      });
  });

  importFile?.addEventListener('change', () => {
    const file = importFile.files?.[0];
    if (!file) return;
    void file.text().then((txt) => {
      importText.value = txt;
      showStatus(`Loaded ${file.name} — click Import to apply`, '');
    });
  });

  document.getElementById('importBtn')?.addEventListener('click', () => {
    if (importModal) importModal.classList.remove('hidden');
  });

  document.getElementById('cancelImportBtn')?.addEventListener('click', () => {
    if (importModal) importModal.classList.add('hidden');
  });

  document.getElementById('doImportBtn')?.addEventListener('click', () => {
    void postJson('/api/providers/import', { json: importText.value }).then(({ ok, data }) => {
      if (ok) {
        catalog = data;
        if (importModal) importModal.classList.add('hidden');
        importText.value = '';
        showStatus('Imported providers catalog cleanly', 'ok');
        render();
      } else {
        showStatus(data.error || 'Import failed', 'err');
      }
    });
  });

  document.getElementById('logsBtn')?.addEventListener('click', () => {
    void postJson('/api/open-logs', {});
  });

  document.getElementById('restartBtn')?.addEventListener('click', () => {
    void postJson('/api/restart', {});
  });

  void refresh();
})();
