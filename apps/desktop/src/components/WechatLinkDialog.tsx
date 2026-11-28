// 正文里点微信文章内链的确认弹窗：仿微信客户端「即将打开公众号 X 的内容」，
// 先解析出公众号名与标题再让用户选——取消 / 存入收件箱 / 允许（浏览器打开）。
import * as React from 'react';
import type { ReadingModel } from '../hooks/useReading';
import { desktop } from '../lib/desktop';
import { reading, type WechatLinkMeta } from '../lib/reading';
import { Icon } from './Icon';

/** 同一条链接整个会话只抓一次：文章内链常被反复点，解析要跨 2MB 的页面。 */
const resolvedCache = new Map<string, Promise<WechatLinkMeta>>();

function resolveMeta(url: string): Promise<WechatLinkMeta> {
  let pending = resolvedCache.get(url);
  if (!pending) {
    pending = reading.resolveWechatLink(url);
    resolvedCache.set(url, pending);
    // 失败不缓存：多半是临时网络问题，下次点击原样重试。
    pending.catch(() => resolvedCache.delete(url));
  }
  return pending;
}

interface WechatLinkDialogProps {
  /** 归一化后的绝对链接（相对内链已在点击处补好域名）。 */
  url: string;
  model: ReadingModel;
  onClose: () => void;
}

export function WechatLinkDialog({ url, model, onClose }: WechatLinkDialogProps) {
  const [meta, setMeta] = React.useState<WechatLinkMeta | null>(null);
  const [resolveError, setResolveError] = React.useState<string | null>(null);
  const [saving, setSaving] = React.useState(false);
  const [saved, setSaved] = React.useState(false);
  const [saveError, setSaveError] = React.useState<string | null>(null);
  const cardRef = React.useRef<HTMLDivElement>(null);

  React.useEffect(() => {
    let alive = true;
    resolveMeta(url)
      .then((resolved) => {
        if (alive) {
          setMeta(resolved);
          setResolveError(null);
        }
      })
      .catch((caught) => {
        if (alive) setResolveError(caught instanceof Error ? caught.message : String(caught));
      });
    return () => {
      alive = false;
    };
  }, [url]);

  // Escape / 点遮罩都取消；焦点交给卡片，键盘用户 Tab 一下就到按钮。
  React.useEffect(() => {
    cardRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented) onClose();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onClose]);

  // 「已存入收件箱」停留一瞬再关：反馈要被看见，列表里的「解析中」徽标随后跟上。
  React.useEffect(() => {
    if (!saved) return undefined;
    const timer = window.setTimeout(onClose, 1400);
    return () => window.clearTimeout(timer);
  }, [saved, onClose]);

  const save = async () => {
    if (saving || saved) return;
    setSaving(true);
    setSaveError(null);
    const ok = await model.add(url);
    setSaving(false);
    if (ok) setSaved(true);
    else setSaveError('存入失败，请稍后重试');
  };

  const resolving = !meta && !resolveError;
  const nickname = meta?.nickname ?? null;
  const title = meta?.title ?? null;

  return (
    <div className="wx-link-dialog" onClick={onClose}>
      <div
        className="wx-link-dialog__card"
        ref={cardRef}
        role="alertdialog"
        aria-modal="true"
        aria-label="打开微信内容"
        tabIndex={-1}
        onClick={(event) => event.stopPropagation()}
      >
        {resolving ? (
          <p className="wx-link-dialog__heading" aria-busy="true">正在解析链接内容…</p>
        ) : resolveError ? (
          <>
            <p className="wx-link-dialog__heading">未能解析这条链接</p>
            <p className="wx-link-dialog__title">{resolveError}</p>
            <p className="wx-link-dialog__meta">{url}</p>
          </>
        ) : (
          <>
            <p className="wx-link-dialog__heading">
              {nickname ? (
                <>即将打开公众号 “{nickname}” 的内容</>
              ) : (
                '即将打开微信文章'
              )}
            </p>
            {title && <p className="wx-link-dialog__title">《{title}》</p>}
            {(meta?.author || meta?.publish_time) && (
              <p className="wx-link-dialog__meta">
                {[meta.author, meta.publish_time].filter(Boolean).join(' · ')}
              </p>
            )}
          </>
        )}
        {saved ? (
          <p className="wx-link-dialog__saved" role="status">
            <Icon name="check" /> 已存入收件箱，正文在后台解析
          </p>
        ) : (
          <div className="wx-link-dialog__actions">
            <button type="button" className="wx-link-dialog__cancel" onClick={onClose}>
              取消
            </button>
            <button
              type="button"
              className="wx-link-dialog__save"
              disabled={saving}
              onClick={() => void save()}
            >
              {saving ? '存入中…' : '存入收件箱'}
            </button>
            <button
              type="button"
              className="wx-link-dialog__allow"
              onClick={() => {
                void desktop.openExternal(url);
                onClose();
              }}
            >
              <Icon name="external" /> 允许
            </button>
          </div>
        )}
        {saveError && !saved && <p className="wx-link-dialog__error" role="alert">{saveError}</p>}
      </div>
    </div>
  );
}
