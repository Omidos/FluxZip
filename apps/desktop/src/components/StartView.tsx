import { useState } from "react";
import type { Messages } from "../i18n";
import type { SystemInfo } from "../types";
import { Icon } from "./Icon";
import { ReferenceBenchmarks } from "./Comparison";
import { android, isTauri } from "../api";
import type { StartPreference } from "../startPreferences";
import { StartPreferenceSelect } from "./StartPreferenceSelect";

interface StartViewProps {
  t: Messages;
  system: SystemInfo;
  isPreview: boolean;
  onCreate: () => void;
  onOpen: () => void;
  onBrowse?: () => void;
  sv?: boolean;
  startPreference?:StartPreference;
  onStartPreferenceChange?:(value:StartPreference)=>void;
  onPreviewArchive: () => void;
  onPreviewCompress: () => void;
  onPreviewOperation: () => void;
}

export function StartView({
  t,
  system,
  isPreview,
  onCreate,
  onOpen,
  onBrowse,
  sv,
  startPreference,onStartPreferenceChange,
  onPreviewArchive,
  onPreviewCompress,
  onPreviewOperation,
}: StartViewProps) {
  const [dragging, setDragging] = useState(false);

  if(android)return <section className="md-home">
    <header className="md-home-heading"><h1>{sv?"Arkivhantering":"Archive manager"}</h1><p>{sv?"Komprimera och packa upp direkt på din enhet.":"Compress and extract directly on your device."}</p></header>
    <div className="md-home-list">
      <button className="md-home-row" onClick={onCreate}><span className="md-list-icon primary"><Icon name="archive" size={24}/></span><span className="md-list-copy"><strong>{t.createArchive}</strong><small>{sv?"ZIP, 7z eller TAR.ZST":"ZIP, 7z or TAR.ZST"}</small></span><Icon name="chevronRight" size={22}/></button>
      <button className="md-home-row" onClick={onOpen}><span className="md-list-icon"><Icon name="download" size={24}/></span><span className="md-list-copy"><strong>{t.openArchive}</strong><small>{sv?"Visa innehåll och packa upp":"View contents and extract"}</small></span><Icon name="chevronRight" size={22}/></button>
      <button className="md-home-row" onClick={onBrowse}><span className="md-list-icon"><Icon name="folder" size={24}/></span><span className="md-list-copy"><strong>{sv?"Mina filer":"My files"}</strong><small>{sv?"Bläddra i lagringen":"Browse device storage"}</small></span><Icon name="chevronRight" size={22}/></button>
    </div>
    {startPreference&&onStartPreferenceChange&&<StartPreferenceSelect sv={!!sv} value={startPreference} onChange={onStartPreferenceChange}/>}
    <p className="md-home-note"><Icon name="shield" size={18}/>{sv?"Offline. Filerna lämnar inte din enhet.":"Offline. Your files stay on your device."}</p>
  </section>;

  return (
    <div className="start-view">
      <div
        className={`dropzone ${dragging ? "dragging" : ""}`}
        onDragOver={(e) => {
          e.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          if(!isTauri()) onCreate();
        }}
      >
        <img className="drop-app-icon" src="./fluxzip-icon.svg" alt="" aria-hidden="true"/>

        <h1 className="drop-title">{dragging ? t.dropActive : t.dropTitle}</h1>
        <p className="drop-subtitle">{t.dropSubtitle}</p>

        <div className="start-actions">
          <button className="btn primary" onClick={onCreate}>
            <Icon name="plus" size={18} />
            {t.createArchive}
          </button>
          <button className="btn secondary" onClick={onOpen}>
            <Icon name="archive" size={18} />
            {t.openArchive}
          </button>
        <button className="btn secondary" onClick={onBrowse}><Icon name="folder" size={18}/>{sv?"Mina filer":"My files"}</button>
        </div>

        <p className="format-note">{t.formatSupportNote}</p>
      </div>

      <div className="start-footer">
        {startPreference&&onStartPreferenceChange&&<StartPreferenceSelect sv={!!sv} value={startPreference} onChange={onStartPreferenceChange}/>}
        <div className="status-pills">
          <span className="pill">
            <Icon name="cpu" size={14} />
            {system.cpuCores} {t.coresLabel}
          </span>
          {system.hardware?.accelerationSummary && (
            <span className="pill ok">
              <Icon name="zap" size={14} />
              {system.hardware.accelerationSummary}
            </span>
          )}
          <span className="pill ok">
            <Icon name="shield" size={14} />
            {system.hasSevenzip ? t.engineReady : "ZIP · 7z · Zstd (native)"}
          </span>
          {system.hardware?.gpuName && (
            <span className="pill subtle">
              GPU: {system.hardware.gpuName}
            </span>
          )}
          <span className="pill subtle">
            <Icon name="check" size={14} />
            {system.os === "android"
              ? "Android ARM64"
              : system.os === "macos"
                ? "macOS Universal (Apple Silicon + Intel)"
                : system.os === "linux"
                  ? t.linuxNote
                  : t.perUserNote}
          </span>
        </div>

        <ReferenceBenchmarks sv={!!sv}/>
        {isPreview && (
          <div className="preview-links">
            <span className="muted-sm">{t.recentPreview}:</span>
            <button className="link-btn" onClick={onPreviewCompress}>
              {t.navCompress}
            </button>
            <button className="link-btn" onClick={onPreviewArchive}>
              {t.navArchive}
            </button>
            <button className="link-btn" onClick={onPreviewOperation}>
              BlockGrid
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
