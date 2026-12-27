import { android } from "../api";
import { useState } from "react";
import { formatBytes } from "../format";
import type { Messages } from "../i18n";
import type {
  ArchiveFormat,
  CompressionProfile,
  CompressRequest,
  InputSummary,
  OverwritePolicy,
} from "../types";
import { Icon } from "./Icon";

interface CompressViewProps {
  t: Messages;
  inputs: InputSummary[];
  cpuCores: number;
  onChoose: () => void;
  sv: boolean;
  onRemoveInput: (path: string) => void;
  onClearInputs: () => void;
  onPickOutput: (defaultName: string) => Promise<string | null>;
  onStart: (req: CompressRequest) => void;
  onBack: () => void;
}

const PROFILE_FORMAT: Record<CompressionProfile, ArchiveFormat> = {
  fast_zip: "zip",
  smallest_7z: "seven_zip",
  ultra_fast_zst: "tar_zst",
};

const PROFILE_EXT: Record<CompressionProfile, string> = {
  fast_zip: ".zip",
  smallest_7z: ".7z",
  ultra_fast_zst: ".tar.zst",
};

export function CompressView({
  t,
  inputs,
  cpuCores,
  onChoose,
  sv,
  onRemoveInput,
  onClearInputs,
  onPickOutput,
  onStart,
  onBack,
}: CompressViewProps) {
  const [review, setReview] = useState(false);
  const [downloads, setDownloads] = useState(true);
  const [profile, setProfile] = useState<CompressionProfile>("fast_zip");
  const [level, setLevel] = useState(6);
  const [threads, setThreads] = useState(0);
  const [blockSize, setBlockSize] = useState(2 * 1024 * 1024);
  const [volumeSize, setVolumeSize] = useState<number | null>(null);
  const [password, setPassword] = useState("");
  const [encryptHeaders, setEncryptHeaders] = useState(true);
  const [overwrite, setOverwrite] = useState<OverwritePolicy>("error");
  const [showAdvanced, setShowAdvanced] = useState(false);

  const defaultBase =
    inputs.length > 0
      ? inputs[0].name.replace(/\.[^.]+$/, "")
      : "archive";
  const [outputPath, setOutputPath] = useState("");

  const format = PROFILE_FORMAT[profile];
  const totalBytes = inputs.reduce((s, i) => s + i.sizeBytes, 0);
  const totalFiles = inputs.reduce((s, i) => s + i.fileCount, 0);

  const selectProfile = (next: CompressionProfile) => {
    setProfile(next);
    setReview(true);
    document.querySelector(".app-main")?.scrollTo(0,0);
    if (!inputs.length) onChoose();
    if (next === "fast_zip") setLevel(6);
    if (next === "smallest_7z") setLevel(7);
    if (next === "ultra_fast_zst") setLevel(3);
    if (!outputPath) return;
    setOutputPath((prev) =>
      prev.replace(/\.(zip|7z|tar\.zst|tar\.xz|tar\.gz|tar)$/i, "") +
      PROFILE_EXT[next],
    );
  };

  const handleBrowse = async () => {
    const picked = await onPickOutput(`${defaultBase}${PROFILE_EXT[profile]}`);
    if (picked) setOutputPath(picked);
  };

  const handleSubmit = async () => {
    if (inputs.length === 0) return;
    const output = android
      ? (outputPath.trim() || defaultBase).replace(/\.(zip|7z|tar\.zst)$/i, "") + PROFILE_EXT[profile]
      : outputPath || await onPickOutput(defaultBase + PROFILE_EXT[profile]);
    if (!output) return;
    onStart({
      inputs: inputs.map((i) => i.path),
      output,
      downloads,
      format,
      level,
      threads,
      blockSize,
      volumeSize,
      password: password.trim() ? password : null,
      encryptHeaders: profile === "smallest_7z" && encryptHeaders,
      overwrite,
    });
  };

  const levelHint =
    level === 0
      ? t.levelStore
      : level <= 3
        ? t.levelFast
        : level <= 6
          ? t.levelBalanced
          : t.levelSmallest;

  return (
    <div className={review ? "panel-view review" : "panel-view"}>
      <div className="view-header">
        <div>
          <h1>{review ? t.compressHeading + " · " + PROFILE_EXT[profile].slice(1).toUpperCase() : t.compressHeading}</h1>
          {!review && <p className="subtitle">{t.compressSub}</p>}
        </div>
        <button className="btn ghost" onClick={() => review ? setReview(false) : onBack()}>
          <Icon name="arrowLeft" size={16} />
          {t.backBtn}
        </button>
      </div>

      {/* 3 human-friendly compression profiles */}
      {!review && <div className="profile-grid" role="radiogroup" aria-label={t.compressHeading}>
        <button
          type="button"
          role="radio"
          aria-checked={profile === "fast_zip"}
          className={`profile-card ${profile === "fast_zip" ? "selected" : ""}`}
          onClick={() => selectProfile("fast_zip")}
        >
          <div className="profile-top">
            <span className="profile-icon teal">
              <Icon name="zap" size={18} />
            </span>
            <span className="badge">{t.profileFastZipBadge}</span>
          </div>
          <div className="profile-title">{t.profileFastZipTitle}</div>
          <div className="profile-desc">{t.profileFastZipDesc}</div>
        </button>

        <button
          type="button"
          role="radio"
          aria-checked={profile === "smallest_7z"}
          className={`profile-card ${profile === "smallest_7z" ? "selected" : ""}`}
          onClick={() => selectProfile("smallest_7z")}
        >
          <div className="profile-top">
            <span className="profile-icon amber">
              <Icon name="minimize" size={18} />
            </span>
            <span className="badge">{t.profileSmallestBadge}</span>
          </div>
          <div className="profile-title">{t.profileSmallestTitle}</div>
          <div className="profile-desc">{t.profileSmallestDesc}</div>
        </button>

        <button
          type="button"
          role="radio"
          aria-checked={profile === "ultra_fast_zst"}
          className={`profile-card ${profile === "ultra_fast_zst" ? "selected" : ""}`}
          onClick={() => selectProfile("ultra_fast_zst")}
        >
          <div className="profile-top">
            <span className="profile-icon slate">
              <Icon name="cpu" size={18} />
            </span>
            <span className="badge">{t.profileZstBadge}</span>
          </div>
          <div className="profile-title">{t.profileZstTitle}</div>
          <div className="profile-desc">{t.profileZstDesc}</div>
        </button>
      </div>}
      {review && <>
      {/* Input files card */}
      <section className="card">
        <div className="card-header">
          <div className="card-title-row">
            <h2>{t.inputsHeading}</h2>
            {inputs.length > 0 && (
              <span className="muted-sm">
                {totalFiles.toLocaleString()} {t.entriesCount} · {formatBytes(totalBytes)}
              </span>
            )}
          </div>
          <div className="btn-group">
            <button className="btn small secondary" onClick={onChoose}>
              <Icon name="plus" size={18}/>{sv ? "Filer eller mapp" : "Files or folder"}
            </button>
            {inputs.length > 0 && (
              <button className="btn small ghost" onClick={onClearInputs}>
                {t.clearList}
              </button>
            )}
          </div>
        </div>

        {inputs.length === 0 ? (
          <div className="empty-inline">{t.noInputsYet}</div>
        ) : (
          <ul className="input-list">
            {inputs.map((item) => (
              <li key={item.path} className="input-row">
                <Icon name={item.isDir ? "folder" : "file"} size={16} className="row-icon" />
                <span className="row-name" title={item.path}>
                  {item.name}
                </span>
                <span className="row-meta">{formatBytes(item.sizeBytes)}</span>
                <button
                  className="icon-btn"
                  aria-label={`Remove ${item.name}`}
                  onClick={() => onRemoveInput(item.path)}
                >
                  <Icon name="x" size={14} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* Output + collapsible Advanced */}
      <section className="card">
        <div className="field-row">
          <label htmlFor="output-path" className="field-label">
            {t.outputLabel}
          </label>
          <div className="input-with-btn">
            <input
              id="output-path"
              type="text"
              className="text-input mono"
              placeholder={defaultBase + PROFILE_EXT[profile]}
              value={outputPath}
              onChange={(e) => setOutputPath(e.target.value)}
            />
            {!android && <button className="btn secondary" onClick={handleBrowse}>
              {t.browse}
            </button>}
          </div>
        </div>

        {android && <div className="save-choice">
          <button className="btn" aria-pressed={downloads} onClick={() => setDownloads(true)}><Icon name="download"/>{sv ? "Hämtade filer" : "Downloads"}</button>
          <button className="btn" aria-pressed={!downloads} onClick={() => setDownloads(false)}>{sv ? "Spara som…" : "Save as…"}</button>
        </div>}
        <button
          type="button"
          className="disclosure-toggle"
          aria-expanded={showAdvanced}
          onClick={() => setShowAdvanced((v) => !v)}
        >
          <Icon name={showAdvanced ? "chevronDown" : "chevronRight"} size={16} />
          <span>{t.advancedTitle}</span>
        </button>

        {showAdvanced && (
          <div className="advanced-grid">
            <div className="field">
              <label htmlFor="comp-level">
                {t.levelLabel}: <strong>{level}</strong> ({levelHint})
              </label>
              <input
                id="comp-level"
                type="range"
                min={0}
                max={9}
                value={level}
                onChange={(e) => setLevel(Number(e.target.value))}
              />
            </div>

            <div className="field">
              <label htmlFor="comp-threads">{t.threadsLabel}</label>
              <select
                id="comp-threads"
                className="select-input"
                value={threads}
                onChange={(e) => setThreads(Number(e.target.value))}
              >
                <option value={0}>
                  {t.threadsAuto} ({cpuCores})
                </option>
                {[1, 2, 4, 8, 12, 16].filter((n) => n <= cpuCores || n === 1).map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </div>

            {profile === "fast_zip" && (
              <div className="field">
                <label htmlFor="comp-block">{t.blockSizeLabel}</label>
                <select
                  id="comp-block"
                  className="select-input"
                  value={blockSize}
                  onChange={(e) => setBlockSize(Number(e.target.value))}
                >
                  <option value={256 * 1024}>256 KiB</option>
                  <option value={512 * 1024}>512 KiB</option>
                  <option value={1024 * 1024}>1 MiB</option>
                  <option value={2 * 1024 * 1024}>2 MiB</option>
                  <option value={4 * 1024 * 1024}>4 MiB</option>
                  <option value={8 * 1024 * 1024}>8 MiB</option>
                </select>
              </div>
            )}

            <div className="field" hidden={android}>
              <label htmlFor="comp-vol">{t.volumeSizeLabel}</label>
              <select
                id="comp-vol"
                className="select-input"
                value={volumeSize ?? ""}
                onChange={(e) =>
                  setVolumeSize(e.target.value ? Number(e.target.value) : null)
                }
              >
                <option value="">{t.volumeNone}</option>
                <option value={100 * 1024 * 1024}>100 MiB</option>
                <option value={500 * 1024 * 1024}>500 MiB</option>
                <option value={1024 * 1024 * 1024}>1 GiB</option>
                <option value={4 * 1024 * 1024 * 1024}>4 GiB</option>
              </select>
            </div>

            <div className="field">
              <label htmlFor="comp-pw">{t.passwordLabel}</label>
              <input
                id="comp-pw"
                type="password"
                className="text-input"
                placeholder={t.passwordPlaceholder}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </div>

            <div className="field" hidden={android}>
              <label htmlFor="comp-overwrite">{t.overwriteLabel}</label>
              <select
                id="comp-overwrite"
                className="select-input"
                value={overwrite}
                onChange={(e) => setOverwrite(e.target.value as OverwritePolicy)}
              >
                <option value="error">{t.overwriteError}</option>
                <option value="skip">{t.overwriteSkip}</option>
                <option value="overwrite">{t.overwriteReplace}</option>
              </select>
            </div>

            {profile === "smallest_7z" && password.length > 0 && (
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={encryptHeaders}
                  onChange={(e) => setEncryptHeaders(e.target.checked)}
                />
                <span>{t.encryptHeadersLabel}</span>
              </label>
            )}
          </div>
        )}
      </section>

      <div className="action-bar">
        <span className="muted-sm">
          {formatBytes(totalBytes)} → <strong>{(outputPath || defaultBase + PROFILE_EXT[profile]).split(/[\\/]/).pop()}</strong>
        </span>
        <button
          className="btn primary"
          disabled={inputs.length === 0}
          onClick={handleSubmit}
        >
          <Icon name="archive" size={16} />
          {t.startCompressBtn}
        </button>
      </div>
      </>}
    </div>
  );
}
