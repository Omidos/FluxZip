import { useState } from "react";
import { android, isTauri } from "../api";
import { formatBytes, formatDuration, formatEta, formatSpeed } from "../format";
import type { Messages } from "../i18n";
import type { OperationSummary, ProgressEvent } from "../types";
import { BlockGrid } from "./BlockGrid";
import { HardwareMonitor } from "./HardwareMonitor";
import { Icon } from "./Icon";
import type { HardwareInfo } from "../types";

export type OperationState =
  | { status: "running"; mode: "compress" | "extract" | "test"; progress: ProgressEvent }
  | { status: "done"; mode: "compress" | "extract" | "test"; summary: OperationSummary; partial?:boolean }
  | { status: "error"; mode: "compress" | "extract" | "test"; message: string; cancelled?: boolean };

interface OperationViewProps {
  sv: boolean;
  t: Messages;
  state: OperationState;
  cpuCores?: number;
  hardware?: HardwareInfo;
  showHardware?: boolean;
  onCancel: () => void;
  onDone: () => void;
  onRetry?: () => void;
  onOpenArchive?: (path: string) => void;
  onOpenDestination?: (path:string, isArchive:boolean)=>Promise<void>;
  onBrowseDestination?: (path:string)=>void;
}

export function OperationView({
  sv,
  t,
  state,
  cpuCores = 8,
  hardware,
  showHardware = false,
  onCancel,
  onDone,
  onRetry,
  onOpenArchive,
  onOpenDestination,
  onBrowseDestination,
}: OperationViewProps) {
  const [openError,setOpenError] = useState("");
  const androidPath=state.status==="done"&&android?state.summary.output_paths[0]||"":"";
  const androidDirect=androidPath.startsWith("/")||androidPath.startsWith("tree/");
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

  if(android){
    const result=state.status==="done"?state.summary:null;
    const progress=state.status==="running"?state.progress:null;
    const original=result?(state.mode==="extract"?result.output_bytes:result.input_bytes):0;
    const packed=result?(state.mode==="extract"?result.input_bytes:result.output_bytes):0;
    const saved=original-packed;
    const stats:[string,string][]=result?[
      [sv?"Tid":"Elapsed",formatDuration(result.elapsed_ms)],
      [sv?"Hastighet":"Speed",formatSpeed(result.speed_bytes_per_sec)],
      [state.mode==="extract"?(sv?"Arkivstorlek":"Archive size"):(sv?"Ursprunglig storlek":"Original size"),formatBytes(result.input_bytes)],
      [state.mode==="extract"?(sv?"Uppackad storlek":"Extracted size"):(sv?"Slutlig storlek":"Final size"),formatBytes(result.output_bytes)],
      [sv?"Filer":"Files",result.files_count.toLocaleString()],
      [sv?"Mappar":"Folders",result.directories_count?.toLocaleString()??"—"],
      ...(state.mode!=="test"&&state.status==="done"&&!state.partial?[[sv?"Komprimeringsgrad":"Compression ratio",original>0?`${(packed/original*100).toFixed(1)}%`:"—"] as [string,string]]:[])
    ]:progress?[[t.speedLabel,formatSpeed(progress.speed_bytes_per_sec)],[t.etaLabel,formatEta(progress.eta_seconds,t.calculating)],[sv?"Filer":"Files",`${progress.files_processed} / ${progress.total_files}`],[t.engineLabel,progress.engine]]:[];
    return <section className="md-operation-screen">
      <header className="md-screen-bar"><button className="icon-btn" disabled={state.status==="running"} onClick={state.status==="error"&&onRetry?onRetry:onDone} aria-label={t.backBtn}><Icon name="arrowLeft" size={24}/></button><h2>{state.mode==="compress"?(sv?"Komprimering":"Compression"):state.mode==="extract"?(sv?"Uppackning":"Extraction"):(sv?"Kontrollera arkiv":"Verify archive")}</h2></header>
      <div className="md-operation-content">
        <section className={`md-operation-hero ${state.status}`}>
          {state.status!=="running"&&<div className="md-status-icon"><Icon name={state.status==="done"?"checkCircle":state.cancelled?"cancelCircle":"alert"} size={38}/></div>}
          <h1>{title}</h1>
          {state.status==="running"?<><strong className="md-progress-rate">{Math.round(percent)}%</strong><progress className="md-linear-progress" max={100} value={percent} aria-label={sv?"Förlopp":"Progress"}/><p className="md-current-file">{progress?.current_entry||""}</p></>:state.status==="done"?<><p className="md-current-file">{result?.output_paths[0]?.split(/[\\/]/).filter(Boolean).pop() || t.integrityOk}</p>{state.mode!=="test"&&!state.partial&&<div className="md-result-metric"><strong>{saved<0?"−":""}{formatBytes(Math.abs(saved))}</strong><span>{sv?"Sparat utrymme i arkivet":"Space saved in archive"}</span></div>}</>:<p className="md-error-message">{state.message}</p>}
        </section>
        {stats.length>0&&<dl className="md-result-list">{stats.map(([label,value])=><div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>}
        {state.status==="running"&&<details className="md-more-progress"><summary>{sv?"Tekniska detaljer":"Technical details"}</summary><BlockGrid percent={percent} active={true} labelPending={t.blocksLegendPending} labelActive={t.blocksLegendActive} labelDone={t.blocksLegendDone}/><p>{t.blocksLabel} {state.progress.blocks_completed}/{state.progress.blocks_total}</p></details>}
        {openError&&<p role="alert" className="error-text">{openError}</p>}
      </div>
      <footer className="md-bottom-actions md-operation-actions">{state.status==="running"?<button className="btn secondary" onClick={onCancel}>{t.cancelBtn}</button>:<><button className="btn ghost" onClick={onDone}>{state.status==="error"?(sv?"Till start":"Home"):(sv?"Klar":"Done")}</button>{state.status==="error"&&onRetry&&<button className="btn primary" onClick={onRetry}>{sv?"Ändra och försök igen":"Edit and retry"}</button>}{state.status==="done"&&androidDirect&&androidFolder&&state.mode!=="test"&&onBrowseDestination&&<button className="btn secondary" onClick={()=>onBrowseDestination(androidFolder)}><Icon name="folder" size={20}/>{sv?"Öppna mapp":"Open folder"}</button>}{state.status==="done"&&state.mode==="compress"&&state.summary.output_paths[0]&&onOpenArchive&&<button className="btn primary" onClick={()=>onOpenArchive(androidDirect?state.summary.output_paths[0]:"")}><Icon name="archive" size={20}/>{androidDirect?t.openArchiveResult:t.openArchive}</button>}</>}</footer>
    </section>;
  }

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

        {showHardware && state.status === "running" && (
          <HardwareMonitor
            sv={sv}
            active={true}
            cpuCores={cpuCores}
            hardware={hardware}
            engine={state.progress.engine}
          />
        )}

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
              {state.status==="error"&&onRetry&&<button className="btn primary" onClick={onRetry}>{sv?"Ändra och försök igen":"Edit and retry"}</button>}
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
