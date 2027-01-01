import * as React from 'react';
import { createRoot } from 'react-dom/client';
import { onBackButtonPress } from '@tauri-apps/api/app';
import { isAndroidRuntime } from '../lib/platform';
import { Icon } from './Icon';
import './ActionDialog.css';

// A separate modal stays above the note drawer and settings, even when the
// initiating menu unmounts. Native dialog restores focus to the previous layer.
function ask<T>(title: string, render: (accept: (value: T) => void) => React.ReactNode): Promise<T | null> {
  if (document.querySelector('.action-dialog')) return Promise.resolve(null);
  return new Promise(resolve => {
    const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const dialog = document.createElement('dialog');
    dialog.className = 'action-dialog';
    dialog.setAttribute('aria-labelledby', 'action-title');
    document.body.append(dialog);
    const root = createRoot(dialog);
    let result: T | null = null;
    // Leave system back navigation alone outside this modal. Registration
    // can finish after a fast tap on Cancel, so keep the pending promise.
    const back = isAndroidRuntime()
      ? onBackButtonPress(() => dialog.close()).catch(() => null)
      : null;
    dialog.onclose = () => {
      void back?.then(listener => listener?.unregister()).catch(console.error);
      root.unmount();
      dialog.remove();
      if (previousFocus?.isConnected) previousFocus.focus({preventScroll:true});
      resolve(result);
    };
    dialog.onkeydown = event => event.stopPropagation();
    dialog.onclick = event => {
      if (event.target === dialog) dialog.close();
    };
    root.render(
      <div className="action-dialog__body" ref={body => {
        if (!body) return;
        if (body.querySelector('#action-description')) dialog.setAttribute('aria-describedby', 'action-description');
        if (!dialog.open) dialog.showModal();
        body.querySelector<HTMLElement>('[data-initial]')?.focus();
      }}>
        <h2 id="action-title">{title}</h2>
        {render(value => { result = value; dialog.close(); })}
      </div>,
    );
  });
}

function Cancel() {
  return <button type="button" data-initial onClick={event => event.currentTarget.closest('dialog')?.close()}>取消</button>;
}

export function confirmAction(title: string, description: string, action: string, danger = true) {
  return ask<boolean>(title, accept => <>
    <p id="action-description">{description}</p>
    <div className="action-dialog__actions">
      <Cancel />
      <button type="button" className={danger ? 'is-danger' : 'is-primary'} onClick={() => accept(true)}>{action}</button>
    </div>
  </>);
}

export function confirmNoteDelete(title?: string) {
  const firstLine = Array.from(title?.trim().split('\n', 1)[0] ?? '');
  const name = firstLine.slice(0, 56).join('') + (firstLine.length > 56 ? '…' : '');
  return confirmAction('删除这条随记？', name ? `「${name}」删除后无法恢复。` : '删除后无法恢复。', '删除');
}

export function chooseExportDestination() {
  return ask<'downloads' | 'tree'>('保存到', accept => <>
    <button type="button" className="action-dialog__place" onClick={() => accept('downloads')}><Icon name="download" />下载目录 <small>推荐</small></button>
    <button type="button" className="action-dialog__place" onClick={() => accept('tree')}><Icon name="folder" />选择其他目录<Icon name="chevron-right" /></button>
    <div className="action-dialog__actions"><Cancel /></div>
  </>);
}

export function requestBrowserPage() {
  return ask<{ url: string; html: string }>('导入网页', accept => (
    <form onSubmit={event => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      accept({ url: String(data.get('url')).trim(), html: String(data.get('html')) });
    }}>
      <label>网页地址<input name="url" type="url" placeholder="https://" required data-initial /></label>
      <label>页面 HTML<textarea name="html" rows={4} placeholder="粘贴从开发者工具复制的 outerHTML" required /></label>
      <div className="action-dialog__actions"><Cancel /><button className="is-primary" type="submit">导入</button></div>
    </form>
  ));
}
