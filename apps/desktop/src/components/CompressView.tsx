import { android, chooseAndroidDestination } from "../api";
import { useEffect, useState } from "react";
import { formatBytes } from "../format";
import type { Messages } from "../i18n";
import type {
  ArchiveFormat,
  CompressionProfile,
  CompressRequest,
  InputSummary,
  OverwritePolicy,
} from "../types";
import { Icon, type IconName } from "./Icon";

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
  const [step, setStep] = useState(0);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(()=>{
    const back=(event:Event)=>{
      if(step>0){event.preventDefault();setStep(step-1);}
    };
    window.addEventListener("fluxzip:wizardBack",back);
    return()=>window.removeEventListener("fluxzip:wizardBack",back);
  },[step]);
  const [destination, setDestination] = useState("downloads");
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
      ? (inputs[0].isDir ? inputs[0].name : inputs[0].name.replace(/\.[^.]+$/, ""))
      : "archive";
  const [outputPath, setOutputPath] = useState("");

  const format = PROFILE_FORMAT[profile];
  const absoluteOutput=/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(outputPath) && !/[\\/]$/.test(outputPath) && !/^(?:\.|\.\.)$/.test(outputPath.split(/[\\/]/).pop()||"");
  const totalBytes = inputs.reduce((s, i) => s + i.sizeBytes, 0);
  const totalFiles = inputs.reduce((s, i) => s + i.fileCount, 0);

  const selectProfile = (next: CompressionProfile) => {
    setProfile(next);
    setStep(1);
    setError("");
    if (!inputs.length) onChoose();
    if (next === "fast_zip") setLevel(6);
    if (next === "smallest_7z") setLevel(7);
    if (next === "ultra_fast_zst") setLevel(3);
    if(!outputPath)return;
    if(!android){setOutputPath("");return;}
    setOutputPath(prev=>prev.replace(/\.(zip|7z|tar\.zst|tar\.xz|tar\.gz|tar)$/i,"") + PROFILE_EXT[next]);
  };

  const handleBrowse = async () => {
    setError("");
    try {
      if (android) {
        const picked = await chooseAndroidDestination();
        if (picked) setDestination(picked);
      } else {
        const picked = await onPickOutput(`${defaultBase}${PROFILE_EXT[profile]}`);
        if (picked) setOutputPath(picked);
      }
    } catch (e) {
      setError(String(e));
    }
  };

  const handleSubmit = async () => {
    if (!inputs.length || busy) return;
    setError("");
    if (!android && !absoluteOutput) return;
    const name = outputPath.trim() || defaultBase;
    if (android && (name === "." || name === ".." || /[\\/]/.test(name))) {
      setError(sv ? "Ange endast ett filnamn." : "Enter a file name only.");
      return;
    }
    const output = android
      ? name.replace(/\.(zip|7z|tar\.zst)$/i, "") + PROFILE_EXT[profile]
      : outputPath.toLowerCase().endsWith(PROFILE_EXT[profile])?outputPath:outputPath+PROFILE_EXT[profile];
    setBusy(true);
    onStart({
      inputs: inputs.map((i) => i.path),
      output,
      downloads: destination === "downloads",
      ...(android ? {destination} : {}),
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
    <div className="panel-view wizard">
      {android?<><header className="md-screen-bar"><button className="icon-btn" aria-label={t.backBtn} onClick={()=>step?setStep(step-1):onBack()}><Icon name="arrowLeft" size={24}/></button><div className="md-screen-heading"><h2>{t.compressHeading}</h2><p>{sv?"Steg":"Step"} {step+1}/3 · {(sv?["Format","Filer","Inställningar"]:["Format","Files","Settings"])[step]}</p></div></header><div className="md-step-progress" role="progressbar" aria-label={sv?"Komprimeringssteg":"Compression steps"} aria-valuemin={0} aria-valuemax={3} aria-valuenow={step+1}><span style={{width:`${(step+1)/3*100}%`}}/></div></>:<><div className="wizard-progress" aria-label={sv ? "Steg" : "Steps"}>
        {(sv ? ["Format","Filer","Inställningar"] : ["Format","Files","Settings"]).map((label,i)=>
          <button key={label} type="button" className={i===step?"current":""} aria-current={i===step?"step":undefined} disabled={i>step} onClick={()=>setStep(i)}>
            <span>{i<step?<Icon name="check" size={14}/>:i+1}</span>{label}
          </button>)}
      </div>
      <div className="view-header">
        <div>
          <h1>{step === 0 ? t.compressHeading : step === 1 ? t.inputsHeading : sv ? "Inställningar" : "Settings"}</h1>
          {step === 0 && <p className="subtitle">{t.compressSub}</p>}
        </div>
        <button className="btn ghost" onClick={() => step ? setStep(step-1) : onBack()}>
          <Icon name="arrowLeft" size={16} />
          {t.backBtn}
        </button>
      </div></>}

      <div className="wizard-content">
      {/* 3 human-friendly compression profiles */}
      {step===0&&android&&<><h3 className="md-section-label">{sv?"Välj arkivformat":"Choose archive format"}</h3><div className="md-format-list" role="radiogroup" aria-label={t.compressHeading}>{([
        ['fast_zip','ZIP',t.profileFastZipTitle,t.profileFastZipDesc,'archive'],
        ['smallest_7z','7z',t.profileSmallestTitle,t.profileSmallestDesc,'minimize'],
        ['ultra_fast_zst','TAR.ZST',t.profileZstTitle,t.profileZstDesc,'zap']
      ] as [CompressionProfile,string,string,string,IconName][]).map(([id,name,title,description,icon])=><button type="button" className={`md-format-row ${profile===id?"selected":""}`} key={id} role="radio" aria-checked={profile===id} onClick={()=>selectProfile(id)}><span className="md-list-icon"><Icon name={icon} size={23}/></span><span className="md-list-copy"><strong>{name} · {title}</strong><small>{description}</small></span><span className="md-radio-visual" aria-hidden="true"/></button>)}</div></>}
      {step === 0 && !android && <div className="profile-grid" role="radiogroup" aria-label={t.compressHeading}>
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
      {step === 1 && (
      /* Input files card */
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
      </section>)}

      {step === 2 && (
      /* Output + collapsible Advanced */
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

        {!android && <small className="muted-sm">{sv?"Välj destination eller ange en fullständig sökväg.":"Choose a destination or enter an absolute path."}</small>}
        {android && <div className="md-destination-options" role="radiogroup" aria-label={sv?"Destination":"Destination"}>
          <h3 className="md-section-label">{sv?"Spara i":"Save to"}</h3>
          <button className={`md-format-row ${destination === "downloads"?"selected":""}`} role="radio" aria-checked={destination === "downloads"} onClick={()=>setDestination("downloads")}><Icon name="download" size={22}/><span className="md-list-copy"><strong>{sv?"Hämtade filer":"Downloads"}</strong><small>{sv?"Standardmapp":"Default folder"}</small></span><span className="md-radio-visual"/></button>
          <button className={`md-format-row ${destination !== "downloads"?"selected":""}`} role="radio" aria-checked={destination !== "downloads"} onClick={handleBrowse}><Icon name="folder" size={22}/><span className="md-list-copy"><strong>{sv?"Spara som…":"Save as…"}</strong><small>{sv?"Välj en annan mapp":"Choose another folder"}</small></span><span className="md-radio-visual"/></button>
        </div>}
        {android && destination !== "downloads" && <div className="muted-sm destination-name">{destination.startsWith("tree/") ? (sv ? "Vald systemmapp" : "Selected system folder") : destination}</div>}
        <div className="field">
          <label htmlFor="comp-level">{t.levelLabel}: <strong>{level}</strong> ({levelHint})</label>
          <input id="comp-level" type="range" min={0} max={9} value={level} style={android?({"--slider-progress":`${level/9*100}%`} as import("react").CSSProperties):undefined} onChange={(e) => setLevel(Number(e.target.value))} />
        </div>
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
      </section>)}
      </div>
      {error && <p role="alert" className="error-text">{error}</p>}
      <footer className="action-bar wizard-footer">
        <span className="muted-sm">{inputs.length ? formatBytes(totalBytes) : ""}</span>
        {step === 1 && <button className="btn primary" disabled={!inputs.length} onClick={()=>setStep(2)}>
          {sv ? "Nästa" : "Next"}<Icon name="chevronRight"/>
        </button>}
        {step === 2 && <button className="btn primary" disabled={!inputs.length || busy || (!android && !absoluteOutput)} onClick={handleSubmit}>
          <Icon name="archive" size={16}/>{t.startCompressBtn}
        </button>}
        {step === 0 && <span className="muted-sm">{sv ? "Välj ett format" : "Choose a format"}</span>}
      </footer>
    </div>
  );
}
