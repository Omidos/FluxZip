import { useState } from "react";
import { Comparison } from "./Comparison";
import { android, isTauri } from "../api";
import { formatBytes, formatDuration, formatEta, formatSpeed } from "../format";
import type { Messages } from "../i18n";
import type { OperationSummary, ProgressEvent } from "../types";
import { BlockGrid } from "./BlockGrid";
import { Icon } from "./Icon";

export type OperationState =
  | { status: "running"; mode: "compress" | "extract" | "test"; progress: ProgressEvent }
  | { status: "done"; mode: "compress" | "extract" | "test"; summary: OperationSummary; partial?:boolean }
  | { status: "error"; mode: "compress" | "extract" | "test"; message: string; cancelled?: boolean };

interface OperationViewProps {
  sv: boolean;
  t: Messages;
  state: OperationState;
  onCancel: () => void;
  onDone: () => void;
  onOpenArchive?: (path: string) => void;
  onOpenDestination?: (path:string, isArchive:boolean)=>Promise<void>;
  onBrowseDestination?: (path:string)=>void;
}

export function OperationView({
  sv,
  t,
  state,
  onCancel,
  onDone,
  onOpenArchive,
  onOpenDestination,
  onBrowseDestination,
}: OperationViewProps) {
  const [openError,setOpenError] = useState("");
  const androidPath=state.status==="done"&&android?state.summary.output_paths[0]||"":"";
  const androidDirect=androidPath.startsWith("/");
  const androidFolder=state.mode==="compress"?androidPath.slice(0,androidPath.lastIndexOf("/")):androidPath;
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
                  ? state.summary.output_paths[0] || t.integrityOk
                  : state.message}
            </p>
          </div>
          {(!android || state.status !== "error") && <div className="op-percent mono">{Math.round(percent)}%</div>}
        </div>

        {state.status === "running" && <BlockGrid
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

        {state.status === "done" && (() => {
          const result = state.summary;
          const original = state.mode === "extract" ? result.output_bytes : result.input_bytes;
          const packed = state.mode === "extract" ? result.input_bytes : result.output_bytes;
          const saved = original-packed;
          const stats:[string,string][] = [
            [sv?"Total tid":"Elapsed",formatDuration(result.elapsed_ms)],
            [sv?"Genomsnittlig hastighet":"Average speed",formatSpeed(result.speed_bytes_per_sec)],
            [state.mode==="extract"?(sv?"Arkivstorlek":"Archive size"):(sv?"Ursprunglig storlek":"Original size"),formatBytes(result.input_bytes)],
            [state.mode==="extract"?(sv?"Uppackad storlek":"Extracted size"):(sv?"Slutlig storlek":"Final size"),formatBytes(result.output_bytes)],
            [sv?"Filer":"Files",result.files_count.toLocaleString()],
            [sv?"Mappar":"Folders",result.directories_count?.toLocaleString()??"—"],
          ];
          if(state.mode!=="test"&&!state.partial){
            stats.push([sv?"Sparat utrymme i arkivet":"Space saved in archive",(saved<0?"−":"")+formatBytes(Math.abs(saved))]);
            stats.push([sv?"Komprimeringsgrad (packad/original)":"Compression ratio (packed/original)",original>0?`${(packed/original*100).toFixed(1)}%`:"—"]);
          }
          return <div className="stats-grid result-stats">{stats.map(([label,value])=><div className="stat-box" key={label}>
            <span className="stat-label">{label}</span><span className="stat-value mono">{value}</span>
          </div>)}</div>;
        })()}

        {state.status === "done" && state.mode !== "test" && <Comparison sv={sv} summary={state.summary} extract={state.mode === "extract"}/>}
        {openError && <p role="alert" className="error-text">{openError}</p>}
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
              {state.status === "done" && state.mode !== "test" && isTauri() && !android && (state.summary.destination_dir || state.summary.output_paths[0]) && onOpenDestination &&
                <button className="btn secondary" onClick={()=>{setOpenError("");onOpenDestination(state.summary.destination_dir || state.summary.output_paths[0],!state.summary.destination_dir).catch(e=>setOpenError(String(e)));}}>
                  <Icon name="folder"/>{sv?"Öppna destinationsmapp":"Open destination"}
                </button>}
              {state.status === "done" && androidDirect && androidFolder && state.mode!=="test" && onBrowseDestination &&
                <button className="btn secondary" onClick={()=>onBrowseDestination(androidFolder)}><Icon name="folder"/>{sv?"Öppna destinationsmapp":"Open destination"}</button>}
              {state.status === "done" &&
                state.mode === "compress" &&
                state.summary.output_paths[0] &&
                onOpenArchive && (
                  <button
                    className="btn primary"
                    onClick={() => onOpenArchive(android && !androidDirect ? "" : state.summary.output_paths[0])}
                  >
                    <Icon name="archive" size={16} />
                    {android&&!androidDirect?t.openArchive:t.openArchiveResult}
                  </button>
                )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
