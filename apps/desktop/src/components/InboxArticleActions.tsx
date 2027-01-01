import * as React from 'react';
import { reading } from '../lib/reading';
import { isAndroidRuntime } from '../lib/platform';
import { desktop } from '../lib/desktop';
import { getExportRecord } from '../lib/readingExportRecords';
import { openExportedFile } from '../hooks/useArticleExport';
import { shelves, refreshShelves, changeShelf } from '../lib/inboxLibrary';
import { Icon } from './Icon';
export function ShelfPicker({
  id,
  onClose,
}: {
  id?: string;
  onClose: () => void;
}) {
  const [items, setItems] = React.useState(shelves),
    [name, setName] = React.useState(''),
    [error, setError] = React.useState('');
  const ref = React.useRef<HTMLDialogElement>(null);
  React.useEffect(() => {
    const d = ref.current;
    d?.showModal();
    return () => d?.close();
  }, []);
  React.useEffect(() => {
    const update = () => setItems(shelves());
    window.addEventListener('virgo:shelves', update);
    void refreshShelves().catch(() => setError('读取本机目录失败，请重试。'));
    return () => window.removeEventListener('virgo:shelves', update);
  }, []);
  const [busy, setBusy] = React.useState(false);
  const persist = async (change: Parameters<typeof changeShelf>[0]) => {
    setBusy(true);
    try {
      setItems(await changeShelf(change));
      setError('');
      return true;
    } catch {
      setError('目录未保存，请检查本机存储或重新打开后重试。');
      return false;
    } finally {
      setBusy(false);
    }
  };
  return (
    <dialog
      ref={ref}
      className="r6-dialog"
      onCancel={onClose}
      aria-label={id ? '添加文章到目录' : '创建目录'}
    >
      <header>
        <h2>{id ? '添加到目录' : '创建目录'}</h2>
        <button aria-label="关闭" onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const label = name.trim();
          if (!label) return;
          if (items.some((s) => s.label === label)) {
            setError('已有同名目录');
            return;
          }
          void persist({
            kind: 'create',
            id: crypto.randomUUID(),
            label,
            article: id,
          }).then((ok) => {
            if (ok) setName('');
          });
        }}
      >
        <input
          aria-label="目录名称"
          placeholder="目录名称"
          maxLength={60}
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <button disabled={busy || !name.trim()}>创建</button>
      </form>
      {id &&
        items.map((s) => (
          <label key={s.id}>
            <input
              type="checkbox"
              checked={s.articles.includes(id)}
              disabled={busy}
              onChange={() =>
                void persist({
                  kind: 'assign',
                  id: s.id,
                  article: id,
                  selected: !s.articles.includes(id),
                })
              }
            />
            {s.label}
          </label>
        ))}
      {error && <p role="alert">{error}</p>}
      <button onClick={onClose}>完成</button>
    </dialog>
  );
}
export function FolderPlus() {
  return (
    <svg
      viewBox="0 0 24 24"
      width="18"
      height="18"
      stroke="currentColor"
      fill="none"
      strokeWidth="1.65"
      aria-hidden="true"
    >
      <path d="M3 6h6l2 2h10v12H3zM12 10v7m-3.5-3.5h7" />
    </svg>
  );
}
export function ArticleQuickActions({
  id,
  url,
  text,
}: {
  id: string;
  url: string;
  text?: string;
}) {
  const [notice, setNotice] = React.useState(''),
    record = getExportRecord(id);
  const copy = async (value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setNotice('已复制');
    } catch {
      setNotice('未能复制，请检查剪贴板权限。');
    }
  };
  return (
    <>
      <button
        type="button"
        aria-label="打开"
        title={record ? '打开已保存文件' : '打开原文'}
        onClick={() => {
          if (record)
            void openExportedFile(
              { kind: 'status', message: '', ...record },
              (n) => setNotice(n.message),
            );
          else
            void desktop
              .openExternal(url)
              .catch(() => setNotice('无法打开原文'));
        }}
      >
        <Icon name="external" />
        <span>打开</span>
      </button>
      <button
        type="button"
        aria-label="复制路径"
        disabled={!record}
        title={record ? '复制已保存文件位置' : '先另存为文件才能复制路径'}
        onClick={() => {
          if (!record) return;
          if (record.uri && isAndroidRuntime()) {
            void reading
              .copySavedLocation(record.path, record.uri)
              .then(() => setNotice('已复制保存位置与文件地址'))
              .catch(() => setNotice('复制失败，请重新保存文件后重试。'));
          } else void copy(record.path);
        }}
      >
        <Icon name="copy" />
        <span>复制路径</span>
      </button>
      {text !== undefined && (
        <button
          aria-label="复制全文"
          disabled={!text}
          onClick={() => void copy(text)}
        >
          <Icon name="book" />
          <span>复制全文</span>
        </button>
      )}
      {notice && (
        <small
          role="status"
          className="r6-notice"
          onAnimationEnd={() => setNotice('')}
        >
          {notice}
        </small>
      )}
    </>
  );
}
