import { useState } from "react";
import type { Messages } from "../i18n";
import type { SystemInfo } from "../types";
import { Icon } from "./Icon";

interface StartViewProps {
  t: Messages;
  system: SystemInfo;
  isPreview: boolean;
  onCreate: () => void;
  onOpen: () => void;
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
  onPreviewArchive,
  onPreviewCompress,
  onPreviewOperation,
}: StartViewProps) {
  const [dragging, setDragging] = useState(false);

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
          onCreate();
        }}
      >
        <div className="drop-icon-mark" aria-hidden="true">
          <div className="mini-grid">
            <span className="mg c1" />
            <span className="mg c2" />
            <span className="mg c3" />
            <span className="mg c4" />
          </div>
        </div>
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
        </div>

        <p className="format-note">{t.formatSupportNote}</p>
      </div>

      <div className="start-footer">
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
                : t.perUserNote}
          </span>
        </div>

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
