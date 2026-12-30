import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';

type Settings = { timeout_secs: number; proxy_on_timeout: boolean; proxy_url: string };
const defaults: Settings = { timeout_secs: 30, proxy_on_timeout: false, proxy_url: '' };
const demoKey = 'todo.reading-network-preview.v1';
const native = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

function validate(settings: Settings): string | null {
  if (!Number.isInteger(settings.timeout_secs) || settings.timeout_secs < 1 || settings.timeout_secs > 120)
    return '超时须为 1–120 秒。';
  if (!settings.proxy_url.trim()) return null;
  try {
    const url = new URL(settings.proxy_url.trim());
    if (!['http:', 'https:'].includes(url.protocol) || !url.hostname ||
        url.username || url.password || url.pathname !== '/' || url.search || url.hash ||
        !/:[0-9]+\/?$/.test(settings.proxy_url.trim())) throw new Error();
  } catch { return '请输入包含端口的 HTTP(S) 代理地址，不含账号密码或路径。'; }
  return null;
}

export function ReadingNetworkSettingsPanel() {
  const [settings, setSettings] = React.useState<Settings>(defaults);
  const [seconds, setSeconds] = React.useState('30');
  const [busy, setBusy] = React.useState(true);
  const [ready, setReady] = React.useState(false);
  const [notice, setNotice] = React.useState('');
  const [failed, setFailed] = React.useState(false);

  React.useEffect(() => {
    let mounted = true;
    const load = async () => {
      try {
        const loaded = native() ? await invoke<Settings>('reading_network_settings') :
          { ...defaults, ...JSON.parse(localStorage.getItem(demoKey) ?? '{}') } as Settings;
        if (!mounted) return;
        const value = validate(loaded) ? defaults : loaded;
        setSettings(value); setSeconds(String(value.timeout_secs)); setReady(true);
      } catch {
        if (mounted) { setFailed(true); setNotice('无法读取解析设置，请关闭设置后重试。'); }
      } finally { if (mounted) setBusy(false); }
    };
    void load();
    return () => { mounted = false; };
  }, []);

  const save = async () => {
    const next = { ...settings, timeout_secs: Number(seconds), proxy_url: settings.proxy_url.trim() };
    const error = validate(next);
    if (error) { setFailed(true); setNotice(error); return; }
    setBusy(true); setNotice(''); setFailed(false);
    try {
      const saved = native() ? await invoke<Settings>('reading_save_network_settings', { settings: next }) : next;
      if (!native()) localStorage.setItem(demoKey, JSON.stringify(saved));
      setSettings(saved); setSeconds(String(saved.timeout_secs)); setNotice('已保存，下次解析生效。');
    } catch (cause) { setFailed(true); setNotice(String(cause)); }
    finally { setBusy(false); }
  };

  return (
    <section className="settings-group" aria-labelledby="settings-reading-network">
      <h3 id="settings-reading-network">文章解析</h3>
      <div className="settings-row settings-row--stack">
        <div className="settings-export-affixes settings-export-affixes--stack reading-network-fields">
          <label>
            <span>超时（秒）</span>
            <input type="number" min={1} max={120} step={1} value={seconds}
              disabled={!ready || busy} onChange={event => setSeconds(event.target.value)} />
          </label>
          <label className="settings-row">
            <span className="settings-row__copy">
              <strong>直连超时后使用代理</strong>
              <span>优先使用本机网络。超时后仅重试一次，代理尝试使用相同超时；正文成功后，不等待超时的图片。</span>
            </span>
            <span className="switch">
              <input type="checkbox" role="switch" aria-label="直连超时后使用代理"
                checked={settings.proxy_on_timeout} disabled={!ready || busy}
                onChange={event => setSettings(old => ({ ...old, proxy_on_timeout: event.target.checked }))} />
              <span className="switch__track" aria-hidden="true" />
            </span>
          </label>
          {settings.proxy_on_timeout && (
            <label>
              <span>本机 HTTP 代理</span>
              <input type="url" value={settings.proxy_url} placeholder="http://127.0.0.1:7890"
                disabled={!ready || busy} onChange={event => setSettings(old => ({ ...old, proxy_url: event.target.value }))} />
              <span className="settings-export-affixes__note">请先启动你自己的代理。未填地址时不会自动转发；此设置不属于图片代理 Pro。</span>
            </label>
          )}
          <button type="button" className="line-action" onClick={() => void save()} disabled={!ready || busy}>
            {busy && ready ? '保存中…' : '保存解析设置'}
          </button>
          {notice && <span role={failed ? 'alert' : 'status'} className="settings-export-affixes__note">{notice}</span>}
        </div>
      </div>
    </section>
  );
}
