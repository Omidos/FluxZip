import { Comparison } from "./Comparison";
import { android } from "../api";
import { formatBytes, formatDuration, formatEta, formatSpeed } from "../format";
import type { Messages } from "../i18n";
import type { OperationSummary, ProgressEvent } from "../types";
import { BlockGrid } from "./BlockGrid";
import { Icon } from "./Icon";

export type OperationState =
  | { status: "running"; mode: "compress" | "extract" | "test"; progress: ProgressEvent }
  | { status: "done"; mode: "compress" | "extract" | "test"; summary: OperationSummary }
  | { status: "error"; mode: "compress" | "extract" | "test"; message: string; cancelled?: boolean };

interface OperationViewProps {
  sv: boolean;
  t: Messages;
  state: OperationState;
  onCancel: () => void;
  onDone: () => void;
  onOpenArchive?: (path: string) => void;
}

export function OperationView({
  sv,
  t,
  state,
  onCancel,
  onDone,
  onOpenArchive,
}: OperationViewProps) {
  const title =
    state.status === "done"
      ? t.opDone
      : state.status === "error"
        ? state.cancelled
          ? t.opCancelled
          : t.opError
        : state.mode === "compress"
          ? t.opCompressing
          : state.mode === "extract"
            ? t.opExtracting
            : t.opTesting;

  const percent =
    state.status === "done"
      ? 100
      : state.status === "running"
        ? state.progress.percent
        : 0;

  return (
    <div className="operation-view">
      <div className="op-card">
        <div className="op-header">
          <div>
            <h1 className="op-title">{title}</h1>
            <p className="op-entry mono">
              {state.status === "running"
                ? state.progress.current_entry || "\u00a0"
                : state.status === "done"
                  ? (android && state.mode === "compress" ? state.summary.output_paths[0]?.split("/").pop() : state.summary.output_paths[0]) || t.integrityOk
                  : state.message}
            </p>
          </div>
          {(!android || state.status !== "error") && <div className="op-percent mono">{Math.round(percent)}%</div>}
        </div>

        {(!android || state.status === "running") && <BlockGrid
          percent={percent}
          active={state.status === "running"}
          labelPending={t.blocksLegendPending}
          labelActive={t.blocksLegendActive}
          labelDone={t.blocksLegendDone}
        />}

        {state.status === "running" && (
          <div className="stats-grid">
            <div className="stat-box">
              <span className="stat-label">{t.speedLabel}</span>
              <span className="stat-value mono">
                {formatSpeed(state.progress.speed_bytes_per_sec)}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.etaLabel}</span>
              <span className="stat-value mono">
                {formatEta(state.progress.eta_seconds, t.calculating)}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.blocksLabel}</span>
              <span className="stat-value mono">
                {state.progress.blocks_completed} / {state.progress.blocks_total}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.engineLabel}</span>
              <span className="stat-value mono">{state.progress.engine}</span>
            </div>
          </div>
        )}

        {state.status === "done" && (
          <div className="stats-grid">
            <div className="stat-box">
              <span className="stat-label">{t.elapsedLabel}</span>
              <span className="stat-value mono">
                {formatDuration(state.summary.elapsed_ms)}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.speedLabel}</span>
              <span className="stat-value mono">
                {formatSpeed(state.summary.speed_bytes_per_sec)}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.sizeResultLabel}</span>
              <span className="stat-value mono">
                {formatBytes(state.summary.output_bytes)}
              </span>
            </div>
            <div className="stat-box">
              <span className="stat-label">{t.ratioLabel}</span>
              <span className="stat-value mono">
                {state.summary.ratio_percent.toFixed(1)}%
              </span>
            </div>
          </div>
        )}

        {state.status === "done" && state.mode !== "test" && <Comparison sv={sv} summary={state.summary} extract={state.mode === "extract"}/>}
        <div className="op-actions">
          {state.status === "running" ? (
            <button className="btn secondary" onClick={onCancel}>
              <Icon name="x" size={16} />
              {t.cancelBtn}
            </button>
          ) : (
            <>
              <button className="btn secondary" onClick={onDone}>
                <Icon name="arrowLeft" size={16} />
                {t.doneBackBtn}
              </button>
              {state.status === "done" &&
                state.mode === "compress" &&
                state.summary.output_paths[0] &&
                onOpenArchive && (
                  <button
                    className="btn primary"
                    onClick={() => onOpenArchive(state.summary.output_paths[0])}
                  >
                    <Icon name="archive" size={16} />
                    {t.openArchiveResult}
                  </button>
                )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
