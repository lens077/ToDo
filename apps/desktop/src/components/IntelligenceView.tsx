import * as React from 'react';
import {
  desktop,
  type AuditFindingSummary,
  type AuditRunDetail,
  type AuditRunSummary,
  type RoadmapSummary,
  type StandardsBundle,
} from '../lib/desktop';

interface IntelligenceViewProps {
  projectPath: string | null;
}

export function IntelligenceView({ projectPath }: IntelligenceViewProps) {
  const [runs, setRuns] = React.useState<AuditRunSummary[]>([]);
  const [findings, setFindings] = React.useState<AuditFindingSummary[]>([]);
  const [selected, setSelected] = React.useState<AuditRunDetail | null>(null);
  const [standards, setStandards] = React.useState<StandardsBundle | null>(null);
  const [roadmap, setRoadmap] = React.useState<RoadmapSummary | null>(null);
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const refresh = React.useCallback(async () => {
    if (!projectPath) return;
    setBusy(true);
    setError(null);
    try {
      const [nextRuns, nextFindings, nextStandards, nextRoadmap] = await Promise.all([
        desktop.intelligenceHistory(projectPath),
        desktop.intelligenceFindings(projectPath),
        desktop.intelligenceStandards(projectPath).catch(() => null),
        desktop.intelligenceRoadmap(projectPath).catch(() => null),
      ]);
      setRuns(nextRuns);
      setFindings(nextFindings);
      setStandards(nextStandards);
      setRoadmap(nextRoadmap);
      if (nextRuns[0]) {
        setSelected(await desktop.intelligenceShow(nextRuns[0].id));
      }
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  }, [projectPath]);

  React.useEffect(() => {
    setSelected(null);
    void refresh();
  }, [refresh]);

  const runAudit = React.useCallback(async () => {
    if (!projectPath) return;
    setBusy(true);
    setError(null);
    try {
      const execution = await desktop.intelligenceAudit(projectPath, true);
      setSelected(await desktop.intelligenceShow(execution.outcome.run_id));
      await refresh();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  }, [projectPath, refresh]);

  if (!projectPath) {
    return <p className="source-unavailable">先打开一个项目，才能查看智能审计。</p>;
  }

  const visibleFindings = selected ? selected.findings : findings;

  return (
    <section className="intelligence-view" aria-label="项目智能">
      <header className="intelligence-head">
        <div>
          <p className="eyebrow">PROJECT INTELLIGENCE</p>
          <h1>智能审计</h1>
          <p className="intelligence-sub">Snapshot · AuditRun · Finding · Standards · Roadmap</p>
        </div>
        <div className="intelligence-actions">
          <button type="button" className="button-secondary" disabled={busy} onClick={() => void refresh()}>
            刷新
          </button>
          <button type="button" className="button-primary" disabled={busy} onClick={() => void runAudit()}>
            {busy ? '运行中…' : '运行完整审计'}
          </button>
        </div>
      </header>

      {error && <p className="intelligence-error" role="alert">{error}</p>}

      <div className="intelligence-summary">
        <div><small>运行</small><strong>{runs.length}</strong></div>
        <div><small>活跃 Finding</small><strong>{findings.length}</strong></div>
        <div><small>最近状态</small><strong>{runs[0]?.state ?? '—'}</strong></div>
        <div><small>退出码</small><strong>{runs[0]?.exit_code ?? '—'}</strong></div>
      </div>

      <div className="intelligence-grid">
        <section className="intelligence-panel">
          <h2>审计历史</h2>
          {runs.length === 0 ? <p className="muted">还没有审计运行。</p> : (
            <ul className="intelligence-history">
              {runs.map((run) => (
                <li key={run.id}>
                  <button
                    type="button"
                    className={selected?.run.id === run.id ? 'is-active' : ''}
                    onClick={() => void desktop.intelligenceShow(run.id).then(setSelected)}
                  >
                    <span className={`audit-dot audit-dot--${run.state}`} />
                    <span>
                      <strong>{run.id}</strong>
                      <small>{run.started_at} · {run.scope} · {run.trigger}</small>
                    </span>
                    <em>{run.findings_count}</em>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>

        <section className="intelligence-panel">
          <h2>运行详情</h2>
          {!selected ? <p className="muted">选择一条运行查看规则与证据。</p> : (
            <div className="intelligence-detail">
              <p><code>{selected.run.id}</code> · {selected.run.state} · exit {selected.run.exit_code ?? '—'}</p>
              <p className="muted">snapshot {selected.run.snapshot_id}</p>
              {selected.run.partial_reasons.length > 0 && (
                <p className="intelligence-error">partial: {selected.run.partial_reasons.join('; ')}</p>
              )}
              <ul className="rule-list">
                {selected.rule_states.map((state) => (
                  <li key={state.rule_id}>
                    <span className={state.complete ? 'rule-ok' : 'rule-warn'}>{state.complete ? '✓' : '!'}</span>
                    <code>{state.rule_id}</code>
                    <span>{state.state}</span>
                    <em>{state.finding_count}</em>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </section>

        <section className="intelligence-panel intelligence-panel--wide">
          <h2>Findings</h2>
          {visibleFindings.length === 0 ? <p className="muted">没有 Finding。</p> : (
            <table className="intelligence-table">
              <thead><tr><th>规则</th><th>级别</th><th>消息</th><th>位置</th><th>状态</th></tr></thead>
              <tbody>
                {visibleFindings.map((finding) => (
                  <tr key={finding.id}>
                    <td><code>{finding.rule_id}</code></td>
                    <td>{finding.severity}</td>
                    <td>{finding.message}</td>
                    <td>{finding.path_rel ? `${finding.path_rel}:${finding.line_start ?? ''}` : '—'}</td>
                    <td>{finding.status}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>

        <section className="intelligence-panel">
          <h2>Standards 提案</h2>
          {!standards ? <p className="muted">未生成。</p> : (
            <>
              <p className="muted">类型 {standards.profile.kind} · {standards.acceptance_rules.length} 条验收规则</p>
              <pre className="intelligence-code">{standards.agents_md.content}</pre>
            </>
          )}
        </section>

        <section className="intelligence-panel">
          <h2>Roadmap</h2>
          {!roadmap ? <p className="muted">未配置 `.virgo/roadmap.yaml`。</p> : (
            <ul className="roadmap-list">
              {roadmap.workstreams.map((workstream) => (
                <li key={workstream.id}>
                  <strong>{workstream.title}</strong>
                  <small>{workstream.status} · {workstream.milestones.length} milestones</small>
                  <ul>{workstream.milestones.map((milestone) => <li key={milestone.id}>{milestone.title} · {milestone.status}</li>)}</ul>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </section>
  );
}
