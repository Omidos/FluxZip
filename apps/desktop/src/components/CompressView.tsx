import { android, chooseAndroidDestination, isTauri } from "../api";
import { useEffect, useState, type Dispatch, type SetStateAction } from "react";
import { PROFILE_FORMAT,PROFILE_EXT,PROFILE_LEVEL,validLeaf,nameWithExtension,type CompressDraft } from "../compressDraft";
import { formatBytes } from "../format";
import type { Messages } from "../i18n";
import type {
  CompressionProfile,
  CompressRequest,
  InputSummary,
} from "../types";
import { Icon } from "./Icon";
import {CompressionRecipePanel,compressionIssueText} from "./CompressionRecipePanel";
import {compressionBlockSize,draftIssue} from "../compressionRecipes";

interface CompressViewProps {
  t: Messages;
  inputs: InputSummary[];
  cpuCores: number;
  onChoose: () => void;
  sv: boolean;
  onRemoveInput: (path: string) => void;
  onClearInputs: () => void;
  onPickOutput: (defaultName: string) => Promise<string | null>;
  onStart: (req: CompressRequest) => Promise<void>;
  draft: CompressDraft;
  setDraft: Dispatch<SetStateAction<CompressDraft>>;
  onBack: () => void;
}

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
  draft,
  setDraft,
}: CompressViewProps) {
  const {destination,profile,level,threads,blockSize,volumeSize,password,requirePassword,encryptHeaders,showAdvanced}=draft;
  const update=<K extends keyof CompressDraft>(key:K,value:CompressDraft[K])=>setDraft(prev=>({...prev,[key]:value}));
  const setDestination=(v:string)=>update("destination",v),setLevel=(v:number)=>update("level",v),setThreads=(v:number)=>update("threads",v),setBlockSize=(v:number)=>update("blockSize",v),setVolumeSize=(v:number|null)=>update("volumeSize",v),setPassword=(v:string)=>update("password",v),setEncryptHeaders=(v:boolean)=>update("encryptHeaders",v);
  const setShowAdvanced=(fn:(v:boolean)=>boolean)=>setDraft(prev=>({...prev,showAdvanced:fn(prev.showAdvanced)}));
  const setOutputPath=(v:string)=>update("outputPath",v);
  const [error,setError]=useState("");
  const [busy,setBusy]=useState(false);
  useEffect(()=>{
    const back=(event:Event)=>{event.preventDefault();if(!busy)onBack();};
    window.addEventListener("fluxzip:wizardBack",back);
    return()=>window.removeEventListener("fluxzip:wizardBack",back);
  },[onBack,busy]);
  const defaultBase = inputs.length === 1 ? (inputs[0].isDir ? inputs[0].name : inputs[0].name.replace(/\.[^.]+$/, "")) : (sv?"arkiv":"archive");
  const outputPath=draft.outputPath ?? (defaultBase+PROFILE_EXT[profile]);

  const format = PROFILE_FORMAT[profile];
  const absoluteOutput=/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(outputPath) && !/[\\/]$/.test(outputPath) && !/^(?:\.|\.\.)$/.test(outputPath.split(/[\\/]/).pop()||"");
  const totalBytes = inputs.reduce((s, i) => s + i.sizeBytes, 0);
  const totalFiles = inputs.reduce((s, i) => s + i.fileCount, 0);
  const optionIssue=draftIssue(draft,android,cpuCores,true);

  const selectProfile = (next: CompressionProfile) => {
    if(next===profile)return;
    setDraft(prev=>({...prev,profile:next,level:PROFILE_LEVEL[next],outputPath:prev.outputPath===null?null:nameWithExtension(prev.outputPath,PROFILE_EXT[next])}));
    setError("");
  };

  const handleBrowse = async () => {
    setError("");
    try {
      if (android) {
        const picked = await chooseAndroidDestination();
        if (picked) setDestination(picked);
      } else {
        const picked = await onPickOutput(nameWithExtension(outputPath.split(/[\\/]/).pop() || defaultBase,PROFILE_EXT[profile]));
        if (picked) setOutputPath(picked);
      }
    } catch (e) {
      setError(String(e));
    }
  };

  const handleSubmit = async () => {
    if (!inputs.length || busy) return;
    setError("");
    if(optionIssue){setError(compressionIssueText(optionIssue,sv));return;}
    if (!android && !absoluteOutput && !validLeaf(outputPath)) {setError(sv?"Ange ett filnamn eller en fullständig sökväg.":"Enter a file name or an absolute path.");return;}
    const name = outputPath.trim() || defaultBase;
    if (android && !validLeaf(name)) {
      setError(sv ? "Ange endast ett filnamn." : "Enter a file name only.");
      return;
    }
    const output = android
      ? name.replace(/\.(zip|7z|tar\.zst)$/i, "") + PROFILE_EXT[profile]
      : nameWithExtension(outputPath.trim(),PROFILE_EXT[profile]);
    setBusy(true);
    try { await onStart({
      inputs: inputs.map((i) => i.path),
      output,
      downloads: destination === "downloads",
      ...(android ? {destination} : {}),
      format,
      level,
      threads,
      blockSize:compressionBlockSize(draft),
      volumeSize,
      password: password.trim() ? password : null,
      encryptHeaders: profile === "smallest_7z" && Boolean(password.trim()) && encryptHeaders,
      overwrite:"error",
    }); } finally {setBusy(false);}
  };

  const levelHint =
    level === 0
      ? t.levelStore
      : level <= 3
        ? t.levelFast
        : level <= 6
          ? t.levelBalanced
          : t.levelSmallest;

  const levelControl=<div className="field"><label htmlFor="comp-level">{t.levelLabel}: <strong>{level}</strong> ({levelHint})</label><input id="comp-level" type="range" min={0} max={9} value={level} style={android?({"--slider-progress":`${level/9*100}%`} as import("react").CSSProperties):undefined} onChange={(e)=>setLevel(Number(e.target.value))}/></div>;
      const advancedFields=showAdvanced ? (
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
              <label htmlFor="comp-volume">{t.volumeSizeLabel}</label>
              <select id="comp-volume" className="select-input" value={volumeSize??""} onChange={(e)=>setVolumeSize(e.target.value?Number(e.target.value):null)}>
                <option value="">{t.volumeNone}</option>
                <option value={100*1024*1024}>100 MiB</option>
                <option value={500*1024*1024}>500 MiB</option>
                <option value={1024*1024*1024}>1 GiB</option>
                <option value={4*1024*1024*1024}>4 GiB</option>
              </select>
            </div>
            <div className="field">
              <label htmlFor="comp-pw">{t.passwordLabel}</label>
              <input id="comp-pw" type="password" className="text-input" placeholder={t.passwordPlaceholder} value={password} onChange={e=>setPassword(e.target.value)}/>
            </div>
            {(profile!=="ultra_fast_zst"||requirePassword)&&<label className="checkbox-row"><input id="comp-require-password" type="checkbox" checked={requirePassword} disabled={busy} onChange={e=>update("requirePassword",e.target.checked)}/><span>{sv?"Kräv lösenord innan komprimering":"Require a password before compression"}</span></label>}
            {profile === "smallest_7z" && (password.length > 0 || requirePassword) && (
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
      ) : null;
  const recipePanel=isTauri()?<CompressionRecipePanel {...{draft,setDraft,sv,android,cpuCores,busy}}/>:null;
  const issueNotice=optionIssue?<p className="error-text" role="alert">{compressionIssueText(optionIssue,sv)}</p>:null;
  if(android)return <section className="panel-view wizard md-quick-compress">
    <header className="md-screen-bar"><button className="icon-btn" aria-label={t.backBtn} disabled={busy} onClick={onBack}><Icon name="arrowLeft" size={24}/></button><div className="md-screen-heading"><h2>{t.compressHeading}</h2><p>{sv?"Kontrollera och komprimera":"Review and compress"}</p></div></header>
    <div className="wizard-content md-quick-content">
      <button className="md-setting-row md-selected-summary" onClick={onChoose} disabled={busy}><span className="md-list-icon"><Icon name={inputs.length===1&&inputs[0].isDir?"folder":"select"} size={24}/></span><span className="md-list-copy"><strong>{inputs.length===1?inputs[0].name:sv?`${totalFiles} filer valda`:`${totalFiles} selected files`}</strong><small>{inputs.length?`${totalFiles} ${sv?"filer":"files"} · ${formatBytes(totalBytes)}`:sv?"Välj filer eller en mapp":"Choose files or a folder"}</small></span><span className="md-edit-label">{sv?"Ändra":"Edit"}</span><Icon name="chevronRight" size={24}/></button>
      <div className="field"><label htmlFor="output-path" className="field-label">{t.outputLabel}</label><input id="output-path" type="text" className="text-input" value={outputPath} onChange={e=>setOutputPath(e.target.value)} placeholder={defaultBase+PROFILE_EXT[profile]} disabled={busy}/></div>
      <div className="field"><label htmlFor="archive-format" className="field-label">{sv?"Format":"Format"}</label><select className="select-input" id="archive-format" value={profile} onChange={e=>selectProfile(e.target.value as CompressionProfile)} disabled={busy}><option value="fast_zip">ZIP · {sv?"Bäst kompatibilitet":"Best compatibility"}</option><option value="smallest_7z">7z · {sv?"Minsta filstorlek":"Smallest size"}</option><option value="ultra_fast_zst">TAR.ZST · {sv?"Snabbast":"Fastest"}</option></select></div>
      <button type="button" className="md-setting-row md-dest-choice" disabled={busy} onClick={handleBrowse}><Icon name="folder" size={24}/><span className="md-list-copy"><strong>{sv?"Spara i":"Save to"}</strong><small>{destination==="downloads"?(sv?"Hämtade filer":"Downloads"):destination.startsWith("tree/")?(sv?"Vald systemmapp":"Selected system folder"):destination}</small></span><Icon name="chevronRight" size={24}/></button>
      {destination!=="downloads"&&<button className="btn ghost md-default-dest" onClick={()=>setDestination("downloads")}>{sv?"Använd Hämtade filer":"Use Downloads"}</button>}
      {recipePanel}
      <button type="button" className="disclosure-toggle" aria-expanded={showAdvanced} onClick={()=>setShowAdvanced(v=>!v)}><Icon name={showAdvanced?"chevronDown":"chevronRight"}/><span>{t.advancedTitle}</span></button>
      {showAdvanced&&levelControl}{advancedFields}
      {issueNotice}
      {error&&<p role="alert" className="error-text">{error}</p>}
    </div>
    <footer className="action-bar wizard-footer"><span className="muted-sm">{inputs.length?formatBytes(totalBytes):""}</span><button className="btn primary" disabled={!inputs.length||busy||!!optionIssue} onClick={handleSubmit}><Icon name="archive" size={18}/>{busy?(sv?"Kontrollerar…":"Checking…"):t.startCompressBtn}</button></footer>
  </section>;

  return <section className="panel-view wizard desktop-quick-compress">
    <div className="view-header">
      <div><h1>{t.compressHeading}</h1><p className="subtitle">{sv?"Kontrollera och komprimera":"Review and compress"}</p></div>
      <button className="btn ghost" onClick={onBack} disabled={busy}><Icon name="arrowLeft" size={16}/>{t.backBtn}</button>
    </div>
    <div className="wizard-content desktop-quick-content">
      <section className="quick-inputs">
        <div className="card-header">
          <div className="card-title-row"><h2>{t.inputsHeading}</h2><span className="muted-sm">{inputs.length ? `${totalFiles} ${sv?"filer":"files"} · ${formatBytes(totalBytes)}` : t.noInputsYet}</span></div>
          <div className="btn-group"><button className="btn secondary small" onClick={onChoose} disabled={busy}><Icon name="folder" size={16}/>{inputs.length?(sv?"Ändra":"Edit"):(sv?"Välj filer":"Select files")}</button>{inputs.length>0&&<button className="btn ghost small" onClick={onClearInputs} disabled={busy}>{t.clearList}</button>}</div>
        </div>
        {inputs.length>0&&<ul className="input-list quick-input-list">{inputs.map(item=><li className="input-row" key={item.path}><Icon name={item.isDir?"folder":"file"} size={18}/><span className="row-name" title={item.path}>{item.name}</span><span className="row-meta">{formatBytes(item.sizeBytes)}</span><button className="icon-btn" onClick={()=>onRemoveInput(item.path)} disabled={busy} aria-label={(sv?"Ta bort ":"Remove ")+item.name}><Icon name="x" size={16}/></button></li>)}</ul>}
      </section>
      <div className="field desktop-output"><label htmlFor="output-path">{t.outputLabel}</label><div className="input-with-btn"><input id="output-path" className="text-input" value={outputPath} onChange={e=>setOutputPath(e.target.value)} disabled={busy}/><button className="btn secondary" onClick={handleBrowse} disabled={busy}><Icon name="folder" size={16}/>{t.browse}</button></div><small className="muted-sm">{absoluteOutput?(sv?"Vald destination":"Selected destination"):(sv?"Hämtade filer (eller hem om mappen saknas). Skriv ett namn eller välj en annan plats.":"Downloads (or Home if unavailable). Type a name or select a different location.")}</small></div>
      <div className="field"><label htmlFor="archive-format">{sv?"Format":"Format"}</label><select id="archive-format" className="select-input" value={profile} onChange={e=>selectProfile(e.target.value as CompressionProfile)} disabled={busy}><option value="fast_zip">ZIP · {sv?"Bäst kompatibilitet":"Best compatibility"}</option><option value="smallest_7z">7z · {sv?"Minsta filstorlek":"Smallest size"}</option><option value="ultra_fast_zst">TAR.ZST · {sv?"Snabbast":"Fastest"}</option></select></div>
      {recipePanel}
      <button type="button" className="disclosure-toggle" aria-expanded={showAdvanced} onClick={()=>setShowAdvanced(v=>!v)}><Icon name={showAdvanced?"chevronDown":"chevronRight"} size={16}/>{t.advancedTitle}</button>
      {showAdvanced&&levelControl}{advancedFields}
      {issueNotice}
      {error&&<p role="alert" className="error-text">{error}</p>}
    </div>
    <footer className="action-bar wizard-footer"><span className="muted-sm">{inputs.length?formatBytes(totalBytes):""}</span><button className="btn primary" disabled={!inputs.length||busy||!!optionIssue||(!absoluteOutput&&!validLeaf(outputPath))} onClick={handleSubmit}><Icon name="archive" size={16}/>{busy?(sv?"Kontrollerar…":"Checking…"):t.startCompressBtn}</button></footer>
  </section>;
}
