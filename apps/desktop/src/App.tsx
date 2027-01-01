import * as React from 'react';
import { AiView } from './components/AiView';
import { ContractView } from './components/ContractView';
import { CaptureView } from './components/CaptureView';
import {activeNoteEditors,flushAllNoteEditors} from './components/NoteWorkspace';
import { Icon } from './components/Icon';
import { CommandBar } from './components/CommandBar';
import { ColumnSetupDialog } from './components/ColumnSetupDialog';
import { CompletionDialog, type CompletionDecision } from './components/CompletionDialog';
import { ConfirmCompleteDialog } from './components/ConfirmCompleteDialog';
import { EmptyState } from './components/EmptyState';
import { GoalView } from './components/GoalView';
import { IntelligenceView } from './components/IntelligenceView';
import { PriorityScopeDialog } from './components/PriorityScopeDialog';
import { ProjectPickerDialog } from './components/ProjectPickerDialog';
import { QuadrantView } from './components/QuadrantView';
import { ReaderView } from './components/ReaderView';
import { ReadingView } from './components/ReadingView';
import { MobileTabBar } from './components/MobileTabBar';
import { OnboardingWizard } from './components/OnboardingWizard';
import { ProviderSettings } from './components/ProviderSettings';
import { ReviewView } from './components/ReviewView';
import { SettingsDialog } from './components/SettingsDialog';
import { Sidebar, navItems, type MainView } from './components/Sidebar';
import { confirmDiscardKnowledgeChanges } from './lib/knowledge';
import { WorkspaceView } from './components/WorkspaceView';
import { OverviewView } from './components/OverviewView';
import { StatusBanner } from './components/StatusBanner';
import { useAiFeed } from './hooks/useAiFeed';
import { useDesktop } from './hooks/useDesktop';
import { useReading } from './hooks/useReading';
import { useAppSettings } from './lib/appSettings';
import { trackEvent, trackView } from './lib/analytics';
import { desktop, transportCapabilities, type DesktopTask, type TaskPriority } from './lib/desktop';
import { quadrantGroups } from './lib/quadrant';
import { SourceControls, SourcePreview } from './components/SourceControls';
import { SourceEnrollmentDialog } from './components/SourceEnrollmentDialog';
import { BatchAdoptDialog } from './components/BatchAdoptDialog';
import { commitSourceEnrollment, filterSnapshotBySources, useSourceEnrollment } from './lib/sourceEnrollment';
import { startSyncWatcher, stopSyncWatcher } from './lib/readingSync';
import { reading, type SharedOpenPayload } from './lib/reading';
import { authBridge } from './lib/auth';
import { markAgentHintDismissed, wasAgentHintDismissed } from './lib/onboardingHints';

interface PriorityRequest {
  task: DesktopTask;
  priority: TaskPriority;
  descendantCount: number;
}

interface CompletionRequest {
  task: DesktopTask;
  /** Present when the dialog was opened by a move into Done. */
  destinationColumn?: string;
  settleMove?: (moved: boolean) => void;
}

export function App() {
  // 目标 is the landing view: in-flight work, the queue, and finished work on
  // one surface, so "what should I do now" is answered without navigating.
  const slim = !transportCapabilities();
  const [activeView, setActiveViewRaw] = React.useState<MainView>(slim ? 'reading' : 'goal');
  const setActiveView=React.useCallback((view:MainView)=>{if(!activeNoteEditors())setActiveViewRaw(view);else void flushAllNoteEditors().then(ok=>{if(ok)setActiveViewRaw(view);});},[]);
  const [settingsOpen, setSettingsOpen] = React.useState(false);
  const [settingsSection, setSettingsSection] = React.useState<'tabs' | null>(null);
  const [projectPickerOpen, setProjectPickerOpen] = React.useState(false);
  const [providerSettingsOpen, setProviderSettingsOpen] = React.useState(false);
  const [wizardOpen, setWizardOpen] = React.useState(false);
  // Onboarding-spec §4: 完成 3 个任务后一次性提到 agent 接入，之后不再出现。
  const [agentHintDismissed, setAgentHintDismissed] = React.useState(wasAgentHintDismissed);
  const [completionRequest, setCompletionRequest] = React.useState<CompletionRequest | null>(null);
  const completionRequestRef = React.useRef<CompletionRequest | null>(null);
  const [priorityRequest, setPriorityRequest] = React.useState<PriorityRequest | null>(null);
  const [confirmTask, setConfirmTask] = React.useState<DesktopTask | null>(null);
  const [columnSetup, setColumnSetup] = React.useState<{
    projectPath: string;
    sourcePath: string;
    contextKey: string;
    restoreFocus: HTMLElement | null;
    startTask?: { localId: string; body: string };
  } | null>(null);
  const [appSettings] = useAppSettings();
  // Which views people actually live in: one page view per switch, so Umami's
  // Pages and Journey reports show the hot paths through the app.
  React.useEffect(() => {
    trackView(`/${activeView}`);
  }, [activeView]);
  // 自动对账（决策⑩，一步到位）：账号令牌即同步凭据。登录且有新鲜令牌时
  // 交给 Rust 常驻线程保持 /stream 长连接；未登录/解绑/过期瞬间凭据为空，
  // 停掉连接。凭据（令牌随刷新轮换）变了就接管连接；刷新循环只在临近过期
  // 时续期，连接不会被高频重建。
  React.useEffect(() => {
    let appliedKey: string | null = null;
    const connect = async () => {
      const creds = await authBridge.syncCredentials().catch(() => null);
      if (creds) {
        const key = `${creds.base}|${creds.token}`;
        if (key !== appliedKey) {
          appliedKey = key;
          await startSyncWatcher(creds).catch(() => {});
        }
        return;
      }
      // 未登录 / 解绑 / 令牌将过期：没有可用的账号凭据就不再保持连接。
      if (appliedKey !== null) {
        appliedKey = null;
        await stopSyncWatcher().catch(() => {});
      }
    };
    void connect();
    const unlistenAuth = authBridge.subscribe(() => {
      void connect();
    });
    return () => {
      void unlistenAuth.then((off) => off());
    };
  }, []);
  React.useEffect(() => {
    if (settingsOpen) trackEvent('settings_open');
  }, [settingsOpen]);
  const model = useDesktop(slim);
  const readingModel = useReading();
  // 切回阅读时重新读一次列表：后台对账可能在别的视图里拉到了新条目。
  React.useEffect(() => {
    if (activeView === 'reading') void readingModel.refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeView]);
  // 「在 Virgo 打开」分享入口（决策⑨）：微信文章 → 分享 → 在 Virgo 打开，
  // Rust 已把链接秒回入列并后台解析，这里切到收件箱直接打开这篇。冷启动时
  // 深链事件先于监听器（Tauri 事件不缓存），所以挂载后先取一次待处理槽。
  const readingModelRef = React.useRef(readingModel);
  readingModelRef.current = readingModel;
  React.useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    const openShared = (payload: SharedOpenPayload) => {
      if (!payload.id) return;
      setActiveView('reading');
      void readingModelRef.current.openArticle(payload.id);
      void readingModelRef.current.refresh();
    };
    // The native slot is the durable hand-off for both cold and warm opens.
    // Subscribe first, then drain it; a share between the two cannot be lost.
    let draining = false;
    let requested = false;
    const drain = async () => {
      if (cancelled) return;
      requested = true;
      if (draining) return;
      draining = true;
      try {
        while (!cancelled && requested) {
          requested = false;
          const pending = await reading.takeSharedOpen();
          if (!cancelled && pending) openShared(pending);
        }
      } finally {
        draining = false;
      }
    };
    void (async () => {
      const stop = await reading.onShareOpen(() => void drain());
      if (cancelled) {
        stop();
        return;
      }
      unlisten = stop;
      await drain();
    })().catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const serverReadOnly = transportCapabilities()?.writable === false;
  const readOnly = serverReadOnly || model.sourceBusy;

  // Discovery reports every TODO.md under the root; the board shows the ones
  // the person enrolled. The full snapshot stays with the model (writes,
  // adoption and the enrollment sheet need it); views read the filtered one.
  const enrollment = useSourceEnrollment(model.snapshot);
  const [enrollmentOpen, setEnrollmentOpen] = React.useState(false);
  const [batchAdoptOpen, setBatchAdoptOpen] = React.useState(false);
  const snapshot = React.useMemo(
    () => (model.snapshot ? filterSnapshotBySources(model.snapshot, enrollment.enrolled) : null),
    [model.snapshot, enrollment.enrolled],
  );
  const discovered = model.snapshot?.sources ?? [];
  const showEnrollment = Boolean(model.snapshot?.sources && (enrollmentOpen || enrollment.needsDecision));
  React.useEffect(() => {
    // A remembered selection that is no longer enrolled falls back to the
    // aggregate view rather than showing an empty board for a hidden file.
    const selectedPath = model.snapshot?.selected_source;
    if (enrollment.enrolled && selectedPath && !enrollment.enrolled.has(selectedPath)) void model.selectSource(null);
    if (enrollment.enrolled && model.newTaskSource && !enrollment.enrolled.has(model.newTaskSource)) model.setNewTaskSource(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enrollment.enrolled, model.snapshot?.selected_source, model.newTaskSource]);

  const setLoose = React.useCallback((path: string, loose: boolean) => {
    const current = model.looseSources;
    const next = loose ? [...current.filter((item) => item !== path), path] : current.filter((item) => item !== path);
    void model.setLooseSources(next).then(() => {
      // A loose file has read-only tasks; the preview page is where they are
      // explained and where adoption starts, so land there when turning it on.
      if (loose && model.snapshot?.selected_source !== path) void model.selectSource(path);
    });
  }, [model]);
  const selected = snapshot?.sources?.find((source) => source.path === snapshot?.selected_source);
  const sourceContextKey = JSON.stringify([snapshot?.project_path, snapshot?.selected_source]);
  const sourceBoundUnavailable = Boolean(snapshot?.sources && (!selected || selected.status !== 'managed'));
  // 随记分拣面板与收件箱同源（A′）：进入随记视图时拉最新随记，避免新建
  // 的随记（启动后产生的）不出现在分拣列表里。
  // 依赖用稳定引用（loadCaptures 是 useCallback([])）：model 对象每次渲染都是
  // 新字面量，放进依赖会在 capture 视图上形成 setState 循环。
  const refreshCaptures = model.refreshCaptures;
  React.useEffect(() => {
    if (activeView === 'capture') void refreshCaptures?.();
  }, [activeView, refreshCaptures]);
  React.useEffect(() => {
    completionRequestRef.current?.settleMove?.(false);
    completionRequestRef.current = null;
    setCompletionRequest(null);
    setConfirmTask(null);
    setPriorityRequest(null);
    setColumnSetup(null);
  }, [sourceContextKey, model.sourceBusy]);
  const configureColumns = (task: DesktopTask, restoreFocus: HTMLElement | null, start = false) => {
    const current = model.snapshot;
    const latest = current?.tasks.find((item) => item.id === task.id && item.source_path === task.source_path);
    const source = current?.sources?.find((item) => item.path === task.source_path);
    if (!current || columnSetup || !latest || readOnly || latest.source_writable === false || !source?.writable || source.status !== 'managed'
      || current.columns.some((column) => column.source_path === source.path)) return;
    if (start && (!latest.local_id || latest.column !== null || latest.completed)) return;
    setColumnSetup({ projectPath: current.project_path, sourcePath: source.path, contextKey: sourceContextKey, restoreFocus,
      ...(start ? { startTask: { localId: latest.local_id!, body: latest.body } } : {}) });
  };
  const chooseProject = () => {
    if (desktop.isTauri) void model.chooseProject();
    else setProjectPickerOpen(true);
  };
  // The badge counts what needs attention today: overdue plus due-today work.
  const unrankedCount = snapshot
    ? quadrantGroups(snapshot).filter((group) => group.task.priority === null).length
    : 0;
  const goalCount = snapshot
    ? snapshot.today.overdue.length + snapshot.today.today.length
    : 0;
  const completedCount = model.snapshot
    ? model.snapshot.tasks.filter((task) => task.completed).length
    : 0;
  const showAgentHint = completedCount >= 3 && !agentHintDismissed;
  // The AI feed is global and read independently of the project; the scope
  // toggle inside the view narrows it to sessions under the open root.
  const aiFeed = useAiFeed({ projectPath: model.snapshot?.project_path ?? null, onSnapshot: model.applySnapshot });

  const openCompletion = React.useCallback((request: CompletionRequest) => {
    completionRequestRef.current?.settleMove?.(false);
    completionRequestRef.current = request;
    setCompletionRequest(request);
  }, []);

  React.useEffect(() => () => {
    completionRequestRef.current?.settleMove?.(false);
    completionRequestRef.current = null;
  }, []);

  const setCompleted = React.useCallback((id: string, completed: boolean) => {
    trackEvent(completed ? 'task_complete' : 'task_reopen');
    if (!completed) return model.setCompleted(id, false);
    const task = model.snapshot?.tasks.find((item) => item.id === id);
    if (!task || task.source_writable === false) return Promise.resolve(false);
    const policy = model.snapshot?.sources?.find((source) => source.path === task.source_path)?.completion_policy ?? model.snapshot?.completion_policy;
    if (policy === 'strict') {
      // Strict completion needs a note and an evidence decision; that is the
      // one outcome that still earns a full outcome dialog.
      openCompletion({ task });
      return Promise.resolve(false);
    }
    if (appSettings.confirmCompletion) {
      // A tick is a file write; the one-key gate keeps a stray click from
      // becoming one. Enter confirms, Escape backs out.
      setConfirmTask(task);
      return Promise.resolve(false);
    }
    return model.setCompleted(id, true);
  }, [appSettings.confirmCompletion, model, openCompletion]);

  const moveTask = React.useCallback((id: string, column: string): Promise<boolean> => {
    const task = model.snapshot?.tasks.find((item) => item.id === id);
    const destination = model.snapshot?.columns.find((item) => item.id === column);
    if (!task || !destination || task.source_writable === false) return Promise.resolve(false);
    if (task.source_path !== destination.source_path) return model.moveTask(id, column);
    const enteringDone = destination.done && !task.completed;
    const policy = model.snapshot?.sources?.find((source) => source.path === task.source_path)?.completion_policy ?? model.snapshot?.completion_policy;
    const needsOutcome = enteringDone && (
      policy === 'strict'
      || task.progress !== null
      || task.failed_on !== null
    );
    if (!needsOutcome) return model.moveTask(id, column);

    // Keep the drop pending until the protected outcome write succeeds or the
    // user cancels. This lets the live announcement report the real result.
    return new Promise<boolean>((settleMove) => {
      openCompletion({ task, destinationColumn: column, settleMove });
    });
  }, [model, openCompletion]);

  const requestPriority = React.useCallback((task: DesktopTask, priority: TaskPriority) => {
    if (!task.id || !model.snapshot) return;
    const root = model.snapshot.tasks.findIndex((item) => item.id === task.id);
    let descendants = 0;
    for (let index = root + 1; index < model.snapshot.tasks.length; index += 1) {
      if (model.snapshot.tasks[index].column !== task.column || model.snapshot.tasks[index].indent_level <= task.indent_level) break;
      descendants += 1;
    }
    if (descendants === 0) void model.setPriority(task.id, priority);
    else setPriorityRequest({ task, priority, descendantCount: descendants });
  }, [model]);

  const confirmTick = React.useCallback(async () => {
    if (!confirmTask?.id) return;
    const written = await model.setCompleted(confirmTask.id, true);
    if (written) setConfirmTask(null);
  }, [confirmTask, model]);

  const cancelCompletion = React.useCallback(() => {
    completionRequestRef.current?.settleMove?.(false);
    completionRequestRef.current = null;
    setCompletionRequest(null);
  }, []);

  const confirmCompletion = React.useCallback(async (decision: CompletionDecision) => {
    const taskId = completionRequest?.task.id;
    if (!taskId) return;
    const { destinationColumn, settleMove } = completionRequest;
    const written = decision.outcome === 'done'
      ? destinationColumn
        ? await model.moveTask(taskId, destinationColumn, {
            note: decision.note,
            evidence: decision.evidence,
          })
        : await model.setCompleted(taskId, true, decision.note, decision.evidence)
      : decision.outcome === 'partial'
        ? await model.setPartial(taskId, decision.percent, decision.note)
        : await model.setFailed(taskId, decision.note);
    if (written) {
      settleMove?.(decision.outcome === 'done' && Boolean(destinationColumn));
      if (completionRequestRef.current === completionRequest) {
        completionRequestRef.current = null;
        setCompletionRequest(null);
      }
    }
  }, [completionRequest, model]);

  return (
    <div className={slim ? "app-shell r6-shell" : "app-shell"} data-density={appSettings.density}>
      {slim ? <nav className="r6-nav" aria-label="主要视图"><img className="r6-logo" src="./brand-mark-light.png" alt=""/><strong>Virgo</strong>{([['reading','收件箱'],['capture','随记']] as const).map(([id,label])=><button key={id} aria-current={id===activeView?'page':undefined} onClick={()=>{setSettingsOpen(false);setActiveView(id);}}>{label}</button>)}<button aria-label="设置" onClick={()=>setSettingsOpen(true)}><Icon name="settings"/><span>设置</span></button></nav> : <Sidebar
        activeView={activeView}
        status={model.status}
        readingCount={readingModel.badge}
        goalCount={goalCount}
        unrankedCount={unrankedCount}
        aiCount={aiFeed.attention}
        readOnly={readOnly}
        onChangeView={setActiveView}
        onChooseProject={chooseProject}
        onOpenSettings={() => {
          setSettingsSection(null);
          setSettingsOpen(true);
        }}
      />}

      <div className={`workspace${readOnly ? ' is-read-only' : ''}${showAgentHint ? ' has-agent-hint' : ''}`}>
        {!slim && <CommandBar
          snapshot={snapshot}
          projectBusy={model.busyKeys.has('project')}
          addBusy={model.busyKeys.has('task:new')}
          readOnly={readOnly}
          onChooseProject={chooseProject}
          onRefresh={() => void model.refreshSnapshot()}
          onOpenProviderSettings={() => setProviderSettingsOpen(true)}
          onAddTask={model.addTask}
          newTaskSource={model.newTaskSource}
          onNewTaskSource={(path) => {
            model.setNewTaskSource(path);
            if (path && snapshot?.selected_source && path !== snapshot.selected_source) void model.selectSource(path);
          }}
        />}

        {!slim && showAgentHint && (
          <div className="agent-hint" role="note">
            <div className="agent-hint__copy">
              <strong>让 agent 自动读到这份清单？</strong>
              <span>安装会话钩子后，agent 每次开始工作都会先读任务清单，不必手工粘贴。命令会检测本机已有的 claude / codex 等配置，并在修改前备份。</span>
            </div>
            <code>todo hooks install</code>
            <button
              type="button"
              className="text-action"
              onClick={() => {
                markAgentHintDismissed();
                setAgentHintDismissed(true);
              }}
            >
              知道了
            </button>
          </div>
        )}

        {!slim && readOnly && (
          <div className="read-only-notice" role="status" data-testid="read-only-notice">
            <span className="read-only-notice__mark" aria-hidden="true">RO</span>
            <strong>只读模式</strong>
            <span>此设备仅可查看；新增、完成、拖拽、导入与恢复均已停用。</span>
          </div>
        )}

        {!slim && model.banner && (
          <StatusBanner
            banner={model.banner}
            onDismiss={model.clearBanner}
            onRetry={() => void model.refreshSnapshot()}
          />
        )}

        <main className={`workspace__content${snapshot?.sources ? ' has-sources' : ''}`}>
          {!slim && snapshot?.sources && (
            <SourceControls
              snapshot={snapshot}
              busy={model.sourceBusy || model.busyKeys.has('project')}
              discoveredCount={discovered.length}
              pendingCount={enrollment.pending.length}
              onSelect={(path) => void model.selectSource(path)}
              onAdjustEnrollment={() => setEnrollmentOpen(true)}
              onBatchAdopt={readOnly ? undefined : () => setBatchAdoptOpen(true)}
            />
          )}
          <div className="source-content" key={sourceContextKey}>
          {activeView === 'overview' ? (
            <OverviewView />
          ) : activeView === 'workspaces' ? (
            <WorkspaceView
              onOpenProject={(projectId) => model.openRegisteredProject(projectId)}
              openProjectPath={snapshot?.project_path ?? null}
            />
          ) : activeView === 'reading' && transportCapabilities() ? (
            <div className="inbox-http-note">
              <p className="source-unavailable" role="status">HTTP 项目服务不开放个人阅读库，请使用桌面版。</p>
              {/* 随记视图移出导航（A′）：HTTP 模式下分拣入口挂在阅读占位上。 */}
              <button type="button" className="text-action" onClick={() => setActiveView('capture')}>
                随记分拣 <Icon name="arrow" />
              </button>
            </div>
          ) : activeView === 'reading' && readingModel.open ? (
            <ReaderView key={readingModel.open.id} detail={readingModel.open} model={readingModel} />
          ) : activeView === 'reading' ? (
            <ReadingView model={readingModel} />
          ) : activeView === 'capture' && transportCapabilities() ? (
            <div className="inbox-http-note">
              <p className="source-unavailable" role="status">HTTP 项目服务不开放个人随记，请使用桌面版。不会显示或写入模拟随记。</p>
              {/* 这一屏也是随记分拣的落点：HTTP 模式下同样要给一条回程。 */}
              <button type="button" className="text-action" onClick={() => setActiveView('reading')}>
                返回收件箱 <Icon name="arrow" />
              </button>
            </div>
          ) : activeView === 'capture' ? (
            <CaptureView slim={slim}
              snapshot={snapshot}
              captures={model.captures}
              capturesLoading={model.capturesLoading}
              busyKeys={model.busyKeys}
              partialTriages={model.partialTriages}
              readOnly={readOnly}
              onAppend={model.appendCapture}
              onPersist={async (id, text, expected,revision) => {
                const ok = await readingModel.noteUpdate(id, text, expected,revision);
                if (ok) model.updateCaptureText(id, text);
                return ok;
              }}
              onDelete={model.deleteCapture}
              onTriage={model.triageCapture}
              triageUnavailable={sourceBoundUnavailable || Boolean(selected && !selected.writable)}
              onBack={() => setActiveView('reading')}
            />
          ) : activeView === 'ai' ? (
            <AiView
              feed={aiFeed}
              snapshot={snapshot}
              newTaskSource={model.newTaskSource}
              readOnly={serverReadOnly || model.sourceBusy}
            />
          ) : activeView === 'review' ? (
            sourceBoundUnavailable ? <p className="source-unavailable">扫描、历史与对齐提示词依赖单个来源。请先在「任务来源」选择已管理文件。</p> :
            <ReviewView snapshot={snapshot} readOnly={readOnly || Boolean(selected && !selected.writable)} onApplied={model.applySnapshot} />
          ) : activeView === 'intelligence' ? (
            <IntelligenceView projectPath={snapshot?.project_path ?? null} />
          ) : activeView === 'contract' ? (
            <ContractView readOnly={readOnly} hasCompletedTask={completedCount > 0} />
          ) : selected && selected.status !== 'managed' ? (
            <SourcePreview
              key={`${sourceContextKey}:${selected.revision}:${selected.loose ? 'loose' : ''}`}
              source={selected}
              readOnly={serverReadOnly || model.sourceBusy}
              onAdopt={model.adoptSource}
              onSetLoose={setLoose}
              onBack={() => void model.selectSource(null)}
              parentLabel={navItems.find((item) => item.id === activeView)?.label ?? '任务看板'}
            />
          ) : activeView === 'quadrant' && snapshot ? (
            <QuadrantView
              snapshot={snapshot}
              busyKeys={model.busyKeys}
              readOnly={readOnly}
              onSetCompleted={setCompleted}
              onSetPartial={model.setPartial}
              onSetFailed={model.setFailed}
              onSetBody={readOnly ? undefined : model.setBody}
              onMove={(id, column) => void moveTask(id, column)}
              onSetPriority={(id, priority) => model.setPriority(id, priority, 'subtree')}
              onConfigureColumns={configureColumns}
            />
          ) : snapshot ? (
            <GoalView
              snapshot={snapshot}
              busyKeys={model.busyKeys}
              readOnly={readOnly}
              onSetCompleted={setCompleted}
              onSetPartial={model.setPartial}
              onSetFailed={model.setFailed}
              onSetBody={readOnly ? undefined : model.setBody}
              onMove={moveTask}
              onSetPriority={(id, priority) => { const task = model.snapshot?.tasks.find((item) => item.id === id); if (task) requestPriority(task, priority); }}
              onSetLoose={readOnly ? undefined : setLoose}
              onConfigureColumns={configureColumns}
              onOpenScan={() => setActiveView('review')}
            />
          ) : (
            <EmptyState
              phase={model.phase === 'ready' ? 'load-error' : model.phase}
              onChooseProject={chooseProject}
              onRetry={() => void model.refreshSnapshot()}
              onCreateTodoMd={model.createProject}
            />
          )}
          </div>
        </main>
      </div>

      {!slim && <MobileTabBar
        activeView={activeView}
        counts={{
          reading: readingModel.badge,
          goal: goalCount,
          capture: model.captures.length,
          quadrant: unrankedCount,
          ai: aiFeed.attention,
        }}
        onChangeView={(view) => {
          // 底部导航在设置页打开时仍可见：切换视图即离开设置。
          setActiveView(view);
          setSettingsOpen(false);
        }}
        onOpenSettings={() => {
          setSettingsSection(null);
          setSettingsOpen((open) => !open);
        }}
        settingsOpen={settingsOpen}
        onEditTabs={() => {
          setSettingsSection('tabs');
          setSettingsOpen(true);
        }}
      />}

      {columnSetup && columnSetup.contextKey === sourceContextKey && !model.sourceBusy && (
        <ColumnSetupDialog
          key={JSON.stringify([columnSetup.projectPath, columnSetup.sourcePath, columnSetup.startTask?.localId])}
          projectPath={columnSetup.projectPath}
          sourcePath={columnSetup.sourcePath}
          restoreFocus={columnSetup.restoreFocus}
          startTask={columnSetup.startTask}
          readOnly={serverReadOnly || !model.snapshot?.sources?.some((source) => source.path === columnSetup.sourcePath && source.status === 'managed' && source.writable)
            || model.snapshot.tasks.some((task) => task.source_path === columnSetup.sourcePath && task.source_writable === false)}
          onApply={model.applyColumns}
          onClose={() => setColumnSetup(null)}
        />
      )}
      {projectPickerOpen && <ProjectPickerDialog onClose={() => setProjectPickerOpen(false)} />}
      {!slim && showEnrollment && model.snapshot && (
        <SourceEnrollmentDialog
          key={model.snapshot.project_path}
          projectPath={model.snapshot.project_path}
          sources={discovered}
          enrolled={enrollment.enrolled}
          pending={new Set(enrollment.pending.map((source) => source.path))}
          firstRun={enrollment.needsDecision}
          onCancel={() => {
            // Dismissing the first-run sheet is the same as 全部录入: the board
            // stays complete and 「调整录入…」 remains one click away.
            if (enrollment.needsDecision) commitSourceEnrollment(model.snapshot!.project_path, discovered.map((source) => source.path), []);
            setEnrollmentOpen(false);
          }}
          onConfirm={(paths) => {
            commitSourceEnrollment(model.snapshot!.project_path, paths, discovered.map((source) => source.path));
            setEnrollmentOpen(false);
          }}
        />
      )}
      {batchAdoptOpen && snapshot?.sources && (
        <BatchAdoptDialog
          sources={snapshot.sources.filter((source) => source.status === 'unmanaged')}
          readOnly={readOnly}
          onAdopt={model.adoptSources}
          onClose={() => setBatchAdoptOpen(false)}
        />
      )}
      {priorityRequest && (
        <PriorityScopeDialog
          task={priorityRequest.task}
          descendantCount={priorityRequest.descendantCount}
          priority={priorityRequest.priority}
          busy={Boolean(priorityRequest.task.id && model.busyKeys.has(`task:${priorityRequest.task.id}`))}
          onCancel={() => setPriorityRequest(null)}
          onConfirm={async (scope) => {
            if (!priorityRequest.task.id) return;
            const written = await model.setPriority(priorityRequest.task.id, priorityRequest.priority, scope);
            if (written) setPriorityRequest(null);
          }}
        />
      )}
      {completionRequest && (
        <CompletionDialog
          key={`${completionRequest.task.id ?? completionRequest.task.body}:${completionRequest.destinationColumn ?? 'checkbox'}`}
          task={completionRequest.task}
          initialOutcome="done"
          busy={Boolean(
            completionRequest.task.id
            && model.busyKeys.has(`task:${completionRequest.task.id}`)
          )}
          onCancel={cancelCompletion}
          onConfirm={(decision) => void confirmCompletion(decision)}
        />
      )}
      {confirmTask && (
        <ConfirmCompleteDialog
          task={confirmTask}
          busy={Boolean(confirmTask.id && model.busyKeys.has(`task:${confirmTask.id}`))}
          onCancel={() => setConfirmTask(null)}
          onConfirm={() => void confirmTick()}
        />
      )}
      {settingsOpen && (
        <SettingsDialog slim={slim}
          activeView={activeView}
          onChangeView={async (view) => {
            if (view !== 'workspaces' && !(await confirmDiscardKnowledgeChanges())) return;
            setActiveView(view);
          }}
          initialSection={settingsSection}
          onClose={() => setSettingsOpen(false)}
          onOpenProviderSettings={() => {
            setSettingsOpen(false);
            setProviderSettingsOpen(true);
          }}
          onOpenWizard={() => {
            setSettingsOpen(false);
            setWizardOpen(true);
          }}
        />
      )}
      {providerSettingsOpen && <ProviderSettings onClose={() => setProviderSettingsOpen(false)} />}
      {wizardOpen && (
        <OnboardingWizard
          projectPath={model.snapshot?.project_path ?? null}
          onChooseProject={chooseProject}
          onOpenScan={() => {
            setWizardOpen(false);
            setActiveView('review');
          }}
          onClose={() => setWizardOpen(false)}
        />
      )}
    </div>
  );
}
