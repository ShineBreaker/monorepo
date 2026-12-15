;(() => {
  window.__ModuleLoader__.load({ id: 'dsh-glance-plugin', factory: makeFactory() });

  function makeFactory() {
    return (require) => {
      const React = require('react');
      const h = React.createElement;
      const { useState, useEffect, useCallback } = React;

      const SECTION_TITLES = {
        dsh: 'DSH 连接',
        main_window: '主窗口',
        widget: '悬浮窗',
        pet: '桌宠',
      };

      const CSS_TEXT = `
.dsh-glance-settings{display:flex;flex-direction:column;gap:16px;max-width:720px;color:var(--dsw-alias-label-primary,inherit);font-size:13px;line-height:20px}
.dsh-glance-header{display:flex;flex-direction:column;gap:4px}
.dsh-glance-title{margin:0;font-size:16px;font-weight:600;line-height:24px}
.dsh-glance-path{color:var(--dsw-alias-label-tertiary,#6b7280);font-size:12px;line-height:18px;overflow-wrap:anywhere}
.dsh-glance-loading{padding:12px 0;color:var(--dsw-alias-label-tertiary,#6b7280)}
.dsh-glance-section{display:flex;flex-direction:column;gap:12px;padding:12px 14px;border:1px solid var(--dsw-alias-border-l2,rgba(127,127,127,.32));border-radius:12px;background:var(--dsw-alias-settings-card-fill,transparent)}
.dsh-glance-section-title{margin:0;font-size:14px;font-weight:600;line-height:20px}
.dsh-glance-field{display:flex;flex-direction:column;gap:4px;min-width:0}
.dsh-glance-field-head{display:flex;align-items:center;gap:8px;min-width:0;flex-wrap:wrap}
.dsh-glance-label{display:inline-flex;align-items:center;gap:6px;min-width:0;font-size:12px;line-height:18px;color:var(--dsw-alias-label-secondary,var(--dsw-alias-label-primary,inherit));cursor:pointer}
.dsh-glance-key{font-size:11px;line-height:16px;color:var(--dsw-alias-label-tertiary,#6b7280);font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-weight:400}
.dsh-glance-badge{margin-left:auto;flex:none;padding:1px 6px;border:1px solid var(--dsw-alias-border-l2,rgba(127,127,127,.32));border-radius:999px;font-size:11px;line-height:16px;color:var(--dsw-alias-label-tertiary,#6b7280)}
.dsh-glance-badge.is-hot{color:var(--dsw-alias-state-business-primary,#4176e6);border-color:var(--dsw-alias-state-business-primary,#4176e6)}
.dsh-glance-input{box-sizing:border-box;width:100%;max-width:360px;min-height:28px;padding:4px 8px;border:1px solid var(--dsw-alias-border-l2,rgba(127,127,127,.35));border-radius:8px;background:var(--dsw-alias-bg-layer-1,transparent);color:var(--dsw-alias-label-primary,inherit);font:inherit;font-size:13px;line-height:20px;outline:none}
.dsh-glance-input:focus{border-color:var(--dsw-alias-state-business-primary,#4176e6)}
.dsh-glance-input:disabled{color:var(--dsw-alias-label-tertiary,#6b7280);cursor:default;opacity:.75}
.dsh-glance-check{display:inline-flex;align-items:center;gap:6px;min-height:28px;font-size:13px;color:var(--dsw-alias-label-primary,inherit);cursor:pointer}
.dsh-glance-check input{width:16px;height:16px;margin:0;accent-color:var(--dsw-alias-state-business-primary,#4176e6);cursor:pointer}
.dsh-glance-check input:disabled{cursor:default}
.dsh-glance-note{font-size:11px;line-height:16px;color:var(--dsw-alias-label-tertiary,#6b7280)}
.dsh-glance-field-error{font-size:12px;line-height:18px;color:var(--dsw-alias-state-error-primary,#dc2626)}
.dsh-glance-alert{display:flex;flex-direction:column;gap:4px;padding:8px 10px;border:1px solid transparent;border-radius:8px;font-size:12px;line-height:18px}
.dsh-glance-alert.is-error{border-color:var(--dsw-alias-state-error-primary,#dc2626);color:var(--dsw-alias-state-error-primary,#dc2626);background:color-mix(in srgb,var(--dsw-alias-state-error-primary,#dc2626) 8%,transparent)}
.dsh-glance-actions{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.dsh-glance-btn{box-sizing:border-box;min-height:30px;padding:4px 14px;border:1px solid var(--dsw-alias-border-l2,rgba(127,127,127,.35));border-radius:8px;background:transparent;color:var(--dsw-alias-label-primary,inherit);font:inherit;font-size:13px;line-height:20px;cursor:pointer}
.dsh-glance-btn:hover:not(:disabled){background:var(--dsw-alias-interactive-bg-hover,rgba(127,127,127,.12))}
.dsh-glance-btn:disabled{opacity:.5;cursor:default}
.dsh-glance-btn.is-primary{border-color:var(--dsw-alias-button-info-fill,#2b6fe3);background:var(--dsw-alias-button-info-fill,#2b6fe3);color:var(--dsw-alias-label-on-color,#fff)}
.dsh-glance-btn.is-primary:hover:not(:disabled){filter:brightness(1.05)}
.dsh-glance-saved{font-size:12px;line-height:18px;color:var(--dsw-alias-state-business-primary,#4176e6)}
.dsh-glance-save-error{font-size:12px;line-height:18px;color:var(--dsw-alias-state-error-primary,#dc2626)}
.dsh-glance-attribution{margin-top:4px;padding-top:8px;border-top:1px solid var(--dsw-alias-border-l2,rgba(127,127,127,.32));font-size:11px;line-height:16px;color:var(--dsw-alias-label-tertiary,#6b7280)}
.dsh-glance-link{color:var(--dsw-alias-state-business-primary,#4176e6);text-decoration:none}
.dsh-glance-link:hover{text-decoration:underline}
`;

      function ensureStyle() {
        if (typeof document === 'undefined' || !document.head) return;
        if (document.head.querySelector('style[data-plugin-css="dsh-glance"]')) return;
        const style = document.createElement('style');
        style.setAttribute('data-plugin-css', 'dsh-glance');
        style.textContent = CSS_TEXT;
        document.head.appendChild(style);
      }

      function readJson(response) {
        return response.json().then(data => data, () => null);
      }

      function formatErrors(errors) {
        if (!Array.isArray(errors)) return '';
        return errors
          .map(error => {
            if (!error || typeof error.message !== 'string') return '';
            return error.field ? `${error.field}：${error.message}` : error.message;
          })
          .filter(Boolean)
          .join('；');
      }

      function keyName(entry) {
        const prefix = `${entry.section}.`;
        return entry.key.startsWith(prefix) ? entry.key.slice(prefix.length) : entry.key;
      }

      function groupSchema(entries) {
        const groups = [];
        const bySection = new Map();
        for (const entry of entries) {
          if (!entry || typeof entry.key !== 'string' || typeof entry.section !== 'string') continue;
          let group = bySection.get(entry.section);
          if (!group) {
            group = { section: entry.section, entries: [] };
            bySection.set(entry.section, group);
            groups.push(group);
          }
          group.entries.push(entry);
        }
        return groups;
      }

      function prepareConfigForSubmit(config, schema) {
        const result = {};
        for (const entry of schema) {
          if (!entry || typeof entry.key !== 'string') continue;
          if (!result[entry.section]) result[entry.section] = {};
          const name = keyName(entry);
          const section = config && config[entry.section];
          let value = section ? section[name] : undefined;
          if ((entry.kind === 'int' || entry.kind === 'float') && typeof value === 'string') {
            const trimmed = value.trim();
            if (trimmed !== '' && Number.isFinite(Number(trimmed))) value = Number(trimmed);
          }
          result[entry.section][name] = value;
        }
        return result;
      }

      function configUrl() {
        return new URL('api/dsh-glance/config', document.baseURI).toString();
      }

      function Field(props) {
        const entry = props.entry;
        const value = props.value;
        const readOnly = entry.readOnly === true;
        const inputId = `dsh-glance-${entry.key.replace(/[^A-Za-z0-9_-]+/g, '-')}`;
        const displayValue = value === undefined || value === null ? '' : String(value);
        let control;

        if (entry.kind === 'bool') {
          control = h(
            'label',
            { className: 'dsh-glance-check', htmlFor: inputId },
            h('input', {
              id: inputId,
              type: 'checkbox',
              checked: value === true,
              disabled: readOnly,
              onChange: event => props.onChange(entry, event.target.checked),
            }),
            h('span', {}, value === true ? '已开启' : '已关闭'),
          );
        } else if (entry.kind === 'enum') {
          const options = Array.isArray(entry.options) ? entry.options : [];
          control = h(
            'select',
            {
              id: inputId,
              className: 'dsh-glance-input',
              value: displayValue,
              disabled: readOnly,
              onChange: event => props.onChange(entry, event.target.value),
            },
            options.map(option => h('option', { key: option, value: option }, option)),
          );
        } else if (entry.kind === 'int' || entry.kind === 'float') {
          control = h('input', {
            id: inputId,
            className: 'dsh-glance-input',
            type: 'number',
            value: displayValue,
            min: entry.min,
            max: entry.max,
            step: entry.kind === 'float' ? 'any' : 1,
            disabled: readOnly,
            onChange: event => props.onChange(entry, event.target.value),
          });
        } else {
          control = h('input', {
            id: inputId,
            className: 'dsh-glance-input',
            type: 'text',
            value: displayValue,
            disabled: readOnly,
            onChange: event => props.onChange(entry, event.target.value),
          });
        }

        return h(
          'div',
          { className: 'dsh-glance-field' },
          h(
            'div',
            { className: 'dsh-glance-field-head' },
            h(
              'label',
              { className: 'dsh-glance-label', htmlFor: inputId },
              entry.label,
              ' ',
              h('code', { className: 'dsh-glance-key' }, entry.key),
            ),
            h(
              'span',
              { className: `dsh-glance-badge${entry.hot ? ' is-hot' : ''}` },
              entry.hot ? '立即生效' : '重启后生效',
            ),
          ),
          control,
          entry.note ? h('div', { className: 'dsh-glance-note' }, entry.note) : null,
          props.errors.map((error, index) =>
            h('div', { key: index, className: 'dsh-glance-field-error' }, error.message),
          ),
        );
      }

      function SettingsSection() {
        const [phase, setPhase] = useState('loading');
        const [loadError, setLoadError] = useState('');
        const [config, setConfig] = useState(null);
        const [schema, setSchema] = useState([]);
        const [configPath, setConfigPath] = useState('');
        const [errors, setErrors] = useState([]);
        const [notice, setNotice] = useState(null);
        const [saving, setSaving] = useState(false);

        useEffect(() => {
          ensureStyle();
        }, []);

        const load = useCallback(async () => {
          setPhase('loading');
          setLoadError('');
          setErrors([]);
          setNotice(null);
          try {
            const response = await fetch(configUrl(), { method: 'GET' });
            const data = await readJson(response);
            if (!response.ok) {
              throw new Error(formatErrors(data && data.errors) || `请求失败（HTTP ${response.status}）`);
            }
            if (!data || data.ok !== true) {
              throw new Error(formatErrors(data && data.errors) || '服务器返回了无效响应');
            }
            setConfig(data.config);
            setSchema(Array.isArray(data.schema) ? data.schema : []);
            setConfigPath(typeof data.path === 'string' ? data.path : '');
            setPhase('ready');
          } catch (error) {
            setLoadError(error && error.message ? error.message : String(error));
            setPhase('error');
          }
        }, []);

        useEffect(() => {
          load();
        }, [load]);

        const updateField = useCallback((entry, value) => {
          const name = keyName(entry);
          setConfig(previous => {
            if (!previous) return previous;
            return {
              ...previous,
              [entry.section]: { ...(previous[entry.section] || {}), [name]: value },
            };
          });
          setErrors(previous => previous.filter(error => !error || error.field !== entry.key));
          setNotice(null);
        }, []);

        const save = useCallback(async () => {
          if (!config) return;
          setSaving(true);
          setNotice(null);
          setErrors([]);
          try {
            const response = await fetch(configUrl(), {
              method: 'POST',
              headers: { 'content-type': 'application/json' },
              body: JSON.stringify({ config: prepareConfigForSubmit(config, schema) }),
            });
            const data = await readJson(response);
            if (!response.ok) {
              setNotice({
                kind: 'error',
                text: formatErrors(data && data.errors) || `保存失败（HTTP ${response.status}）`,
              });
              return;
            }
            if (!data || data.ok !== true) {
              const fieldErrors =
                data && Array.isArray(data.errors) && data.errors.length > 0
                  ? data.errors
                  : [{ field: '', message: '保存失败' }];
              setErrors(fieldErrors);
              setNotice(null);
              return;
            }
            setConfig(data.config);
            setErrors([]);
            setNotice({ kind: 'ok', text: '已保存' });
          } catch (error) {
            setNotice({
              kind: 'error',
              text: `保存失败：${error && error.message ? error.message : String(error)}`,
            });
          } finally {
            setSaving(false);
          }
        }, [config, schema]);

        const header = h(
          'div',
          { className: 'dsh-glance-header' },
          h('h2', { className: 'dsh-glance-title' }, 'dsh-glance 设置'),
          configPath
            ? h('div', { className: 'dsh-glance-path' }, `配置文件：${configPath}`)
            : null,
        );

        if (phase === 'loading') {
          return h(
            'div',
            { className: 'dsh-glance-settings' },
            header,
            h('div', { className: 'dsh-glance-loading' }, '正在加载配置…'),
          );
        }

        if (phase === 'error') {
          return h(
            'div',
            { className: 'dsh-glance-settings' },
            header,
            h(
              'div',
              { className: 'dsh-glance-alert is-error' },
              h('strong', {}, '加载配置失败'),
              h('div', {}, loadError),
            ),
            h(
              'div',
              { className: 'dsh-glance-actions' },
              h(
                'button',
                {
                  type: 'button',
                  className: 'dsh-glance-btn is-primary',
                  onClick: load,
                },
                '重试',
              ),
            ),
          );
        }

        const groups = groupSchema(schema);
        const knownKeys = new Set(schema.map(entry => entry.key));
        const errorsByField = new Map();
        const topErrors = [];
        for (const error of errors) {
          if (!error || typeof error.message !== 'string') continue;
          if (typeof error.field === 'string' && knownKeys.has(error.field)) {
            if (!errorsByField.has(error.field)) errorsByField.set(error.field, []);
            errorsByField.get(error.field).push(error);
          } else {
            topErrors.push(error);
          }
        }

        return h(
          'div',
          { className: 'dsh-glance-settings' },
          header,
          topErrors.length > 0
            ? h(
                'div',
                { className: 'dsh-glance-alert is-error' },
                h('strong', {}, '配置未保存，请检查：'),
                topErrors.map((error, index) => h('div', { key: index }, error.message)),
              )
            : null,
          groups.map(group =>
            h(
              'section',
              { key: group.section, className: 'dsh-glance-section' },
              h(
                'h3',
                { className: 'dsh-glance-section-title' },
                SECTION_TITLES[group.section] || group.section,
              ),
              group.entries.map(entry => {
                const name = keyName(entry);
                const value =
                  config && config[entry.section] ? config[entry.section][name] : undefined;
                return h(Field, {
                  key: entry.key,
                  entry,
                  value,
                  errors: errorsByField.get(entry.key) || [],
                  onChange: updateField,
                });
              }),
              group.section === 'pet'
                ? h(
                    'div',
                    { className: 'dsh-glance-attribution' },
                    '桌宠形象与动画素材来自 dsh-pet v0.4.14（',
                    h(
                      'a',
                      {
                        className: 'dsh-glance-link',
                        href: 'https://github.com/PC2005-cloud/dsh-pet',
                        target: '_blank',
                        rel: 'noopener noreferrer',
                      },
                      'https://github.com/PC2005-cloud/dsh-pet',
                    ),
                    '）：代码 MIT 许可，素材按 CC BY-NC-SA 4.0（署名、非商业、相同方式共享）授权。本程序仅只读使用用户本机已安装的 dsh-pet 素材，素材未随本程序分发。',
                  )
                : null,
            ),
          ),
          h(
            'div',
            { className: 'dsh-glance-actions' },
            h(
              'button',
              {
                type: 'button',
                className: 'dsh-glance-btn is-primary',
                disabled: saving,
                onClick: save,
              },
              saving ? '保存中…' : '保存',
            ),
            h(
              'button',
              {
                type: 'button',
                className: 'dsh-glance-btn',
                disabled: saving || !config,
                onClick: load,
              },
              '重新加载',
            ),
            notice && notice.kind === 'ok'
              ? h('span', { className: 'dsh-glance-saved' }, notice.text)
              : null,
            notice && notice.kind === 'error'
              ? h('span', { className: 'dsh-glance-save-error' }, notice.text)
              : null,
          ),
        );
      }

      function apply(ctx) {
        ctx.slots.inject('settings.section', function* () {
          yield ctx.slots.register(
            {
              name: 'settings.section',
              id: 'dsh-glance',
              order: 40,
              label: () => 'dsh-glance',
              inject: () => ({}),
            },
            SettingsSection,
          );
        });
      }

      return { name: 'dsh-glance-plugin', inject: ['slots'], apply };
    };
  }
})();
