import * as React from 'react';
import { reading } from '../lib/reading';
import type { ReadingExportRecord } from '../lib/readingExportRecords';
import { Icon } from './Icon';

type SavedRecord = Pick<ReadingExportRecord, 'articleId' | 'path' | 'uri' | 'receiptId' | 'format'>;

/** Both surfaces use the same native actions. No share happens until the user clicks. */
export function MobileSavedActions({ record, onResave }: { record: SavedRecord; onResave: () => void }) {
  const [busy, setBusy] = React.useState<'copy' | 'share' | null>(null);
  const [message, setMessage] = React.useState<{ text: string; error?: boolean; resave?: boolean } | null>(null);
  const inFlight = React.useRef(false);
  React.useEffect(() => { setMessage(null); }, [record.articleId, record.path, record.receiptId]);
  async function run(action: 'copy' | 'share') {
    if (inFlight.current) return;
    if (action === 'share' && !record.receiptId) {
      setMessage({ text: '这份旧记录没有完整文章包清单，请重新保存 HTML。', error: true, resave: true });
      return;
    }
    if (action === 'copy' && !record.uri) {
      setMessage({ text: '保存位置记录已失效，请重新保存。', error: true, resave: true });
      return;
    }
    inFlight.current = true;
    setBusy(action);
    setMessage(null);
    try {
      if (action === 'copy') {
        await reading.copySavedLocation(record.path, record.uri!);
        setMessage({ text: '已复制保存位置与文件地址' });
      } else {
        await reading.shareSavedArticle(record.articleId, record.receiptId!);
        // The OS chooser is only opened; the receiving app and final sharing are the user's choice.
        setMessage({ text: '请选择分享应用' });
      }
    } catch (cause) {
      setMessage({ text: cause instanceof Error ? cause.message : String(cause), error: true, resave: action === 'share' });
    } finally {
      inFlight.current = false;
      setBusy(null);
    }
  }
  return <span className="reading-mobile-saved-actions">
    <button type="button" className="text-action" disabled={busy !== null} onClick={() => void run('copy')}><Icon name="copy" />{busy === 'copy' ? '复制中…' : '复制保存位置'}</button>
    {record.format === 'html' && <button type="button" className="text-action" disabled={busy !== null} onClick={() => void run('share')}><Icon name="external" />{busy === 'share' ? '正在准备文章包…' : '分享完整文章包'}</button>}
    {message && <span className="reading-mobile-saved-message" role={message.error ? 'alert' : 'status'}>{message.text}{message.resave && <button type="button" className="text-action" disabled={busy !== null} onClick={onResave}>重新保存 HTML</button>}</span>}
  </span>;
}
