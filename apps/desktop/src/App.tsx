import { Files, type FileMode } from "./components/Files";
import { useEffect, useState } from "react";
import {
  android,
  cancelOperation,
  chooseAndroidDestination,
  clearStagedInputs,
  openDestination,
  DEMO_INPUTS,
  DEMO_LISTING,
  getSystemInfo,
  inspectInputs,
  isTauri,
  listArchive,
  pickFiles,
  pickFolder,
  pickSavePath,
  startCompress,
  startExtract,
  testArchive,
} from "./api";
import { ArchiveView } from "./components/ArchiveView";
import { CompressView } from "./components/CompressView";
import { Icon } from "./components/Icon";
import { OperationView, type OperationState } from "./components/OperationView";
import { StartView } from "./components/StartView";
import { isArchiveExtension } from "./format";
import { getMessages } from "./i18n";
import type {
  AppView,
  ArchiveListing,
  CompressRequest,
  InputSummary,
  Lang,
  SystemInfo,
  ThemeMode,
} from "./types";

const DEMO_OPERATION: OperationState = {
  status: "running",
  mode: "compress",
  progress: {
    phase: "compress",
    bytes_processed: 171_798_691,
    total_bytes: 268_435_456,
    compressed_bytes: 29_360_128,
    files_processed: 1,
    total_files: 2,
    current_entry: "kundregister_2026.sqlite",
    speed_bytes_per_sec: 418 * 1024 * 1024,
    eta_seconds: 2.3,
    percent: 64,
    engine: "fluxzip-zip",
    blocks_completed: 164,
    blocks_total: 256,
  },
};

function readInitialParam(key: string): string | null {
  try {
    return new URLSearchParams(window.location.search).get(key);
  } catch {
    return null;
  }
}

function applyTheme(mode: ThemeMode) {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  if (mode === "system") {
    if (meta) meta.content = "light dark";
    delete document.documentElement.dataset.theme;
    try {
      localStorage.removeItem("fluxzip-theme");
    } catch {
      /* ignore */
    }
  } else {
    if (meta) meta.content = mode;
    document.documentElement.dataset.theme = mode;
    try {
      localStorage.setItem("fluxzip-theme", mode);
    } catch {
      /* ignore */
    }
  }
}

export function App() {
  const preview = !isTauri();
  const initialLangParam = readInitialParam("lang");
  const initialThemeParam = readInitialParam("theme");
  const initialViewParam = readInitialParam("view");

  const [lang, setLang] = useState<Lang>(() => {
    if (initialLangParam === "en" || initialLangParam === "sv") return initialLangParam;
    try {
      const saved = localStorage.getItem("fluxzip-lang");
      if (saved === "en" || saved === "sv") return saved;
    } catch {
      /* ignore */
    }
    return navigator.language.toLowerCase().startsWith("sv") ? "sv" : "en";
  });

  const [theme, setTheme] = useState<ThemeMode>(() => {
    if (initialThemeParam === "light" || initialThemeParam === "dark") {
      return initialThemeParam;
    }
    try {
      const saved = localStorage.getItem("fluxzip-theme");
      if (saved === "light" || saved === "dark") return saved;
    } catch {
      /* ignore */
    }
    return "system";
  });

  const [system, setSystem] = useState<SystemInfo>({
    version: "0.4.0",
    cpuCores: 8,
    hasSevenzip: false,
    sevenzipPath: null,
    os: "linux",
  });

  const [view, setView] = useState<AppView>(() => {
    if (
      initialViewParam === "compress" ||
      initialViewParam === "archive" ||
      initialViewParam === "operation"
    ) {
      return initialViewParam;
    }
    return "start";
  });

  const [inputs, setInputs] = useState<InputSummary[]>(() =>
    preview ? DEMO_INPUTS : [],
  );
  const [listing, setListing] = useState<ArchiveListing | null>(() =>
    preview ? DEMO_LISTING : null,
  );
  const [opState, setOpState] = useState<OperationState | null>(() =>
    preview && initialViewParam === "operation" ? DEMO_OPERATION : null,
  );

  const t = { ...getMessages(lang) };
  const sv = lang === "sv";
  if (android) {
    t.dropTitle = sv ? "Hantera arkiv" : "Manage archives";
    t.dropSubtitle = sv ? "Packa och packa upp direkt på mobilen." : "Compress and extract on your device.";
    t.formatSupportNote = "ZIP · 7z · TAR.ZST";
    t.profileSmallestDesc = sv ? "Inbyggd 7z med LZMA2." : "Built-in 7z with LZMA2.";
    t.outputLabel = sv ? "Filnamn" : "File name";
  }
  const [files, setFiles] = useState<FileMode | null>(null);
  const [browserPath,setBrowserPath] = useState<string|null>(null);
  const openFiles=(mode:FileMode,path:string|null=null)=>{setBrowserPath(path);setFiles(mode);};
  const [destination, setDestination] = useState<string[] | null>(null);
  const [extractPath, setExtractPath] = useState("");
  const [extractError, setExtractError] = useState("");
  const [archivePassword, setArchivePassword] = useState("");
  const [secretPrompt,setSecretPrompt] = useState<{path:string;wrong:boolean}|null>(null);
  const [secret,setSecret] = useState("");
  const fullFormats = !android && system.hasSevenzip;
  const reset = () => {
    if(android){setInputs([]);setListing(null);void clearStagedInputs().catch(()=>{});}
    setArchivePassword("");setView("start");
  };
  if(!fullFormats){
    t.formatSupportNote="ZIP · 7z · TAR.ZST";
    t.profileSmallestDesc=sv?"Inbyggd 7z med LZMA2.":"Built-in 7z with LZMA2.";
  }else{
    t.formatSupportNote=sv?"Skapar ZIP, 7z, TAR.ZST · Öppnar även RAR, ISO, WIM, CAB med 7-Zip":"Creates ZIP, 7z, TAR.ZST · Also opens RAR, ISO, WIM, CAB with 7-Zip";
  }
  const running = opState?.status === "running" && view === "operation";
  const beginExtract = (include: string[]) => {
    setDestination(include);
    setExtractPath(android ? "downloads" : preview ? "/demo/restored" : "");
    setExtractError("");
  };
  const selectExtractPath = async () => {
    setExtractError("");
    try {
      const picked = android ? await chooseAndroidDestination() : await pickFolder();
      if (picked) setExtractPath(picked);
    } catch (e) {setExtractError(String(e));}
  };
  useEffect(() => {
    const back = () => {
      if (files) setFiles(null);
      else if (secretPrompt) setSecretPrompt(null);
      else if (destination) setDestination(null);
      else if(view==="compress"){
        const handled=!window.dispatchEvent(new Event("fluxzip:wizardBack",{cancelable:true}));
        if(!handled)reset();
      } else if (!running && view !== "start") reset();
    };
    window.addEventListener("fluxzip:back",back);
    window.addEventListener("popstate",back);
    let disposed=false;
    let unregister:(()=>Promise<void>)|undefined;
    if(android&&(files||secretPrompt||destination||view!=="start")){
      import("@tauri-apps/api/core").then(({addPluginListener})=>addPluginListener("app","back-button",back)).then(listener=>{
        if(disposed)void listener.unregister();else unregister=()=>listener.unregister();
      }).catch(()=>{});
    }
    return () => {disposed=true;void unregister?.();window.removeEventListener("fluxzip:back",back);window.removeEventListener("popstate",back);};
  }, [files,destination,secretPrompt,view,running]);
  useEffect(() => { document.querySelector(".app-main")?.scrollTo(0, 0); }, [view]);
  const [reading, setReading] = useState(false);
  const select = async (action: () => Promise<void>) => {
    if (reading) return;
    setReading(true);
    try {
      await action();
    } catch (error) {
      const message = error && typeof error === "object" && "message" in error
        ? String(error.message) : String(error);
      setOpState({ status: "error", mode: "test", message });
      setView("operation");
    } finally {
      setReading(false);
    }
  };

  useEffect(() => {
    getSystemInfo().then(setSystem).catch(() => {});
  }, []);

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  useEffect(() => {
    document.documentElement.lang = lang;
    try {
      localStorage.setItem("fluxzip-lang", lang);
    } catch {
      /* ignore */
    }
  }, [lang]);

  const toggleTheme = () => {
    const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
    const currentlyDark =
      theme === "dark" || (theme === "system" && prefersDark);
    const target: ThemeMode = currentlyDark ? "light" : "dark";
    const matchesSystem =
      (target === "dark" && prefersDark) || (target === "light" && !prefersDark);
    setTheme(matchesSystem ? "system" : target);
  };

  const toggleLang = () => setLang((prev) => (prev === "sv" ? "en" : "sv"));

  const isCurrentlyDark =
    theme === "dark" ||
    (theme === "system" &&
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-color-scheme: dark)").matches);

  const stage = async (paths: string[]) => {
    if (!android) return paths;
    const treePaths=paths.filter(path=>path.startsWith("tree/"));
    if(!treePaths.length)return paths;
    const { invoke } = await import("@tauri-apps/api/core");
    const staged=await invoke<string[]>("pick_documents", { kind: "tree:" + JSON.stringify(treePaths) });
    return [...paths.filter(path=>!path.startsWith("tree/")),...staged];
  };
  const addInputs = async (paths: string[]) => {
    if (!paths.length) return;
    const summaries = await inspectInputs(await stage(paths));
    if (!summaries.length) throw Error(sv ? "Kunde inte läsa urvalet." : "Cannot read selection.");
    setInputs(prev => {
      const current = files === "browse" ? [] : prev;
      const seen = new Set(current.map(p => p.path));
      return [...current, ...summaries.filter(s => !seen.has(s.path))];
    });
    setView("compress");
  };

  const handleOpenArchive = async (explicitPath?: string, password?: string) => {
    let target = explicitPath ? (await stage([explicitPath]))[0] : undefined;
    if (!target) {
      if (preview) {
        setListing(DEMO_LISTING);
        setView("archive");
        return;
      }
      const picked = await pickFiles(false, [
        {
          name: "Archives",
          extensions: fullFormats ? [
            "zip",
            "zipx",
            "001",
            "7z",
            "tar",
            "gz",
            "tgz",
            "xz",
            "txz",
            "bz2",
            "zst",
            "rar",
            "iso",
            "wim",
            "cab",
          ] : ["zip","7z","tar.zst","zst","tzst"],
        },
      ]);
      target = picked[0];
    }
    if (!target) return;
    try {
      setReading(false);
      const result = await listArchive(target,password);
      setListing(result);
      setArchivePassword(password||"");
      setSecretPrompt(null);
      setView("archive");
    } catch (err) {
      const code=typeof err==="object"&&err&&"code" in err?String(err.code):"";
      if(code==="password_required"||code==="wrong_password"){
        setSecretPrompt({path:target,wrong:code==="wrong_password"});setSecret("");return;
      }
      setOpState({
        status: "error",
        mode: "test",
        message: android && typeof err === "object" && err && "code" in err &&
          (err.code === "backend_unavailable" || err.code === "unsupported")
          ? (sv ? "Arkivet stöds inte. Välj ZIP, 7z eller TAR.ZST." : "Unsupported archive. Select ZIP, 7z or TAR.ZST.")
          : typeof err === "object" && err && "message" in err ? String((err as { message: unknown }).message) : String(err),
      });
      setView("operation");
    }
  };

  useEffect(()=>{
    if(!isTauri()||android||view!=="start")return;
    let disposed=false;
    let off:(()=>void)|undefined;
    import("@tauri-apps/api/webview").then(({getCurrentWebview})=>getCurrentWebview().onDragDropEvent(({payload})=>{
      if(payload.type!=="drop")return;
      const paths=payload.paths;
      if(paths.length===1&&isArchiveExtension(paths[0]))void select(()=>handleOpenArchive(paths[0]));
      else void select(()=>addInputs(paths));
    })).then(unlisten=>{if(disposed)unlisten();else off=unlisten;}).catch(()=>{});
    return()=>{disposed=true;off?.();};
  },[view,system.hasSevenzip]);
  const handleStartCompress = async (req: CompressRequest) => {
    setOpState({
      status: "running",
      mode: "compress",
      progress: {
        phase: "compress",
        bytes_processed: 0,
        total_bytes: inputs.reduce((s, i) => s + i.sizeBytes, 0),
        compressed_bytes: 0,
        files_processed: 0,
        total_files: inputs.reduce((s, i) => s + i.fileCount, 0),
        current_entry: inputs[0]?.name ?? null,
        speed_bytes_per_sec: 0,
        eta_seconds: null,
        percent: 0,
        engine:
          req.format === "seven_zip"
            ? "7-zip"
            : req.format === "tar_zst"
              ? "fluxzip-zstd"
              : "fluxzip-zip",
        blocks_completed: 0,
        blocks_total: 100,
      },
    });
    setView("operation");
    try {
      const summary = await startCompress(req, (progress) => {
        setOpState({ status: "running", mode: "compress", progress });
      });
      setOpState({ status: "done", mode: "compress", summary });
    } catch (err) {
      const code =
        typeof err === "object" && err && "code" in err
          ? String((err as { code: unknown }).code)
          : "";
      const message =
        typeof err === "object" && err && "message" in err
          ? String((err as { message: unknown }).message)
          : String(err);
      setOpState({
        status: "error",
        mode: "compress",
        message,
        cancelled: code === "cancelled",
      });
    }
  };

  const handleExtract = async (include: string[], dest: string) => {
    if (!listing) return;
    if (!dest) return;
    setOpState({
      status: "running",
      mode: "extract",
      progress: {
        phase: "extract",
        bytes_processed: 0,
        total_bytes: listing.total_uncompressed,
        compressed_bytes: listing.total_compressed,
        files_processed: 0,
        total_files: listing.entries.length,
        current_entry: listing.path,
        speed_bytes_per_sec: 0,
        eta_seconds: null,
        percent: 0,
        engine: listing.engine,
        blocks_completed: 0,
        blocks_total: 100,
      },
    });
    setView("operation");
    try {
      const summary = await startExtract(
        {
          archive: listing.path,
          outputDir: dest,
          include,
          threads: 0,
          password: archivePassword || null,
          overwrite: "error",
        },
        (progress) => {
          setOpState({ status: "running", mode: "extract", progress });
        },
      );
      setOpState({ status: "done", mode: "extract", summary, partial: include.length>0 });
    } catch (err) {
      const message =
        typeof err === "object" && err && "message" in err
          ? String((err as { message: unknown }).message)
          : String(err);
      setOpState({ status: "error", mode: "extract", message, cancelled: typeof err === "object" && !!err && "code" in err && err.code === "cancelled" });
    }
  };

  const handleTest = async () => {
    if (!listing) return;
    setOpState({
      status: "running",
      mode: "test",
      progress: {
        phase: "test",
        bytes_processed: 0,
        total_bytes: listing.total_uncompressed,
        compressed_bytes: listing.total_compressed,
        files_processed: 0,
        total_files: listing.entries.length,
        current_entry: listing.path,
        speed_bytes_per_sec: 0,
        eta_seconds: null,
        percent: 0,
        engine: listing.engine,
        blocks_completed: 0,
        blocks_total: 100,
      },
    });
    setView("operation");
    try {
      const summary = await testArchive(listing.path, archivePassword || undefined, (progress) => {
        setOpState({ status: "running", mode: "test", progress });
      });
      setOpState({ status: "done", mode: "test", summary });
    } catch (err) {
      const message =
        typeof err === "object" && err && "message" in err
          ? String((err as { message: unknown }).message)
          : String(err);
      setOpState({ status: "error", mode: "test", message, cancelled: typeof err === "object" && !!err && "code" in err && err.code === "cancelled" });
    }
  };

  return (
    <div className={`app-shell ${android || system.os === "android" ? "android" : system.os === "windows" ? "windows" : "cutefish"}`}>
      {files && <Files sv={sv} mode={files} fullFormats={fullFormats} initialPath={browserPath} close={() => setFiles(null)}
        open={path => { setFiles(null); select(() => handleOpenArchive(path)); }}
        add={paths => { setFiles(null); select(() => addInputs(paths)); }}
        system={folder => {
          setFiles(null);
          select(async () => {
            if (folder) {
              const dir = await pickFolder();
              if (dir) await addInputs([dir]);
            } else await addInputs(await pickFiles(true));
          });
        }}
      />}
      {secretPrompt&&<dialog className="file-dialog destination" ref={el=>{if(el&&!el.open)el.showModal();}} onCancel={e=>{e.preventDefault();setSecretPrompt(null);}}>
        <h2>{t.passwordPromptTitle}</h2><p>{secretPrompt.wrong?(sv?"Fel lösenord, försök igen.":"Wrong password, try again."):t.passwordPromptDesc}</p>
        <form onSubmit={e=>{e.preventDefault();if(secret){const path=secretPrompt.path;setSecretPrompt(null);void select(()=>handleOpenArchive(path,secret));}}}>
          <input type="password" className="text-input" value={secret} onChange={e=>setSecret(e.target.value)} aria-label={t.passwordLabel} autoFocus/>
          <div className="op-actions"><button type="button" className="btn ghost" onClick={()=>setSecretPrompt(null)}>{t.cancelBtn}</button><button type="submit" className="btn primary" disabled={!secret}>{t.confirmBtn}</button></div>
        </form>
      </dialog>}
      {destination && <dialog className="file-dialog destination" ref={el => {if (el && !el.open) el.showModal();}}
        onCancel={e=>{e.preventDefault();setDestination(null);}}>
        <div className="file-head"><h2>{sv ? "Packa upp till" : "Extract to"}</h2><button className="icon-btn" onClick={()=>setDestination(null)} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></div>
        <p>{destination.length ? `${destination.length} ${t.entriesCount}` : sv ? "Alla poster i arkivet" : "All archive entries"}</p>
        {android && <button className={`btn ${extractPath === "downloads" ? "primary" : "secondary"}`} onClick={()=>setExtractPath("downloads")}>
          <Icon name="download"/>{sv ? "Hämtade filer" : "Downloads"}
        </button>}
        <button className="btn secondary" onClick={selectExtractPath}><Icon name="folder"/>{sv ? "Välj destinationsmapp" : "Choose destination folder"}</button>
        {android?<output className="destination-name">{extractPath.startsWith("tree/") ? (sv?"Vald systemmapp":"Selected system folder") : extractPath === "downloads" ? (sv?"Hämtade filer":"Downloads") : extractPath || (sv?"Ingen mapp vald":"No folder selected")}</output>:
          <div className="field"><label htmlFor="extract-path">{sv?"Destinationssökväg":"Destination path"}</label><input id="extract-path" type="text" className="text-input" value={extractPath} onChange={e=>setExtractPath(e.target.value)} placeholder={sv?"Fullständig sökväg":"Absolute path"}/></div>}
        {listing?.encrypted && <label>{t.passwordLabel}<input type="password" className="text-input" value={archivePassword} onChange={e=>setArchivePassword(e.target.value)}/></label>}
        {extractError && <p role="alert">{extractError}</p>}
        <div className="op-actions"><button className="btn ghost" onClick={() => setDestination(null)}>{t.cancelBtn}</button>
          <button className="btn primary" disabled={android?!extractPath:!/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(extractPath)} onClick={()=>{setDestination(null);void handleExtract(destination,extractPath);}}><Icon name="download"/>{sv?"Packa upp":"Extract"}</button></div>
      </dialog>}
      {reading && <div className="read-overlay" role="status"><div>
        {sv ? "Läser filer…" : "Reading files…"}<progress />
      </div></div>}
      <header className="app-header">
        <button className="brand" disabled={running} onClick={reset}>
          <span className="brand-mark" aria-hidden="true">
            <span className="bm c1" />
            <span className="bm c2" />
            <span className="bm c3" />
            <span className="bm c4" />
          </span>
          <span className="brand-text">
            <strong>FluxZip</strong>
            <span className="brand-sub">{t.appTagline}</span>
          </span>
        </button>

        <nav className="top-nav" aria-label="Main">
          <button
            className={`nav-tab ${view === "start" ? "active" : ""}`}
            disabled={running} onClick={reset}
          >
            {android && <span><Icon name="home" size={23} /></span>}
            {t.navStart}
          </button>
          <button
            className={`nav-tab ${view === "compress" ? "active" : ""}`}
            disabled={running} onClick={() => setView("compress")}
          >
            {android && <span><Icon name="minimize" size={23} /></span>}
            {t.navCompress}
          </button>
          <button
            className={`nav-tab ${view === "archive" ? "active" : ""}`}
            disabled={running}
            onClick={() => {
              if (!listing && preview) {setListing(DEMO_LISTING);setView("archive");}
              else if (!listing) openFiles("open");
              else setView("archive");
            }}
          >
            {android && <span><Icon name="archive" size={23} /></span>}
            {t.navArchive}
          </button>
          <button className="nav-tab" disabled={running} onClick={() => openFiles("browse")}>
            {android && <span><Icon name="folder" size={23}/></span>}
            {sv ? "Filer" : "Files"}
          </button>
        </nav>

        <div className="header-controls">
          {preview && <span className="preview-chip">{t.demoBadge}</span>}
          <button
            className="ctrl-btn"
            onClick={toggleLang}
            title={t.langToggleLabel}
            aria-label={t.langToggleLabel}
          >
            <Icon name="globe" size={15} />
            <span>{lang.toUpperCase()}</span>
          </button>
          <button
            className="ctrl-btn icon-only"
            onClick={toggleTheme}
            title={t.themeLabel}
            aria-label={t.themeLabel}
          >
            <Icon name={isCurrentlyDark ? "sun" : "moon"} size={16} />
          </button>
        </div>
      </header>

      <main className="app-main">
        {view === "start" && (
          <StartView
            t={t}
            system={system}
            isPreview={preview}
            onCreate={() => setView("compress")}
            onOpen={() => preview ? handleOpenArchive() : openFiles("open")}
            onPreviewCompress={() => setView("compress")}
            onPreviewArchive={() => {
              setListing(DEMO_LISTING);
              setView("archive");
            }}
            onPreviewOperation={() => {
              setOpState(DEMO_OPERATION);
              setView("operation");
            }}
          />
        )}

        {view === "compress" && (
          <Workflow close={reset}><CompressView
            t={t}
            inputs={inputs}
            cpuCores={system.cpuCores}
            sv={sv}
            onChoose={() => openFiles("compress")}
            onRemoveInput={(p) =>
              setInputs((prev) => prev.filter((item) => item.path !== p))
            }
            onClearInputs={() => setInputs([])}
            onPickOutput={pickSavePath}
            onStart={handleStartCompress}
            onBack={reset}
          /></Workflow>
        )}

        {view === "archive" && listing && (
          <ArchiveView
            t={t}
            listing={listing}
            onBack={reset}
            onTest={handleTest}
            onExtract={beginExtract}
          />
        )}

        {view === "operation" && opState && (
          <OperationView
            t={t}
            sv={sv}
            state={opState}
            onCancel={() => {
              cancelOperation().catch(() => {});
            }}
            onDone={reset}
            onOpenArchive={(p) => handleOpenArchive(p)}
            onBrowseDestination={(p)=>openFiles("browse",p)}
            onOpenDestination={(p, isArchive)=>openDestination(p,isArchive)}
          />
        )}
      </main>
    </div>
  );
}

function Workflow({children,close}:{children:React.ReactNode;close:()=>void}) {
  const [wide,setWide]=useState(window.innerWidth>640 && !android);
  useEffect(()=>{
    const update=()=>setWide(window.innerWidth>640&&!android);
    window.addEventListener("resize",update);
    return ()=>window.removeEventListener("resize",update);
  },[]);
  const show=(el:HTMLDialogElement|null)=>{if(el&&!el.open)el.showModal();};
  return wide?<dialog className="workflow-dialog" ref={show} onCancel={e=>{e.preventDefault();close();}}>{children}</dialog>:<section className="workflow-screen">{children}</section>;
}
