import { PdfPagesLauncher } from "./components/PdfPagesLauncher";
import { FluxProtectLauncher } from "./components/FluxProtectLauncher";
import { AdvancedSearchLauncher } from "./components/AdvancedSearchLauncher";
import { DuplicateFinderLauncher } from "./components/DuplicateFinderLauncher";
import { CleanDiskLauncher } from "./components/CleanDiskLauncher";
import { Files, type FileMode } from "./components/Files";
import { START_VIEW_KEY, readStartPreference, resolveStartup, lookupStartupArchive, type StartPreference } from "./startPreferences";
import { StartPreferenceSelect } from "./components/StartPreferenceSelect";
import { useEffect, useState, useRef, type CSSProperties } from "react";
import {
  android,
  cancelOperation,
  chooseAndroidDestination,
  checkCompressDestination,
  clearStagedInputs,
  openDestination,
  DEMO_INPUTS,
  DEMO_LISTING,
  getSystemInfo,
  getAndroidPalette,
  requestStorageAccess,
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
import { ArchiveConflictDialog, type ArchiveConflict } from "./components/ArchiveConflictDialog";
import { newCompressDraft,baseName,numberedName } from "./compressDraft";
import { ReferenceBenchmarks } from "./components/Comparison";
import { Icon } from "./components/Icon";
import { OperationView, type OperationState } from "./components/OperationView";
import { StartView } from "./components/StartView";
import { isArchiveExtension } from "./format";
import { getMessages } from "./i18n";
import { checkForUpdates, openExternalUrl, verifyCommandForOs, type UpdateInfo } from "./update";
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
  const initialViewParam = preview?readInitialParam("view"):null;
  const [preferredStart,setPreferredStart]=useState<StartPreference>(()=>{try{return readStartPreference(localStorage.getItem(START_VIEW_KEY));}catch{return "files";}});
  const [startupPending,setStartupPending]=useState(!preview&&!android);
  const startupArchive=useRef<Promise<string|null>|null>(null);
  const changeStartPreference=(value:StartPreference)=>{setPreferredStart(value);if(!preview)try{localStorage.setItem(START_VIEW_KEY,value);}catch{/* preference is optional */}};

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

  const [systemColors, setSystemColors] = useState(() => {
    try { return localStorage.getItem("fluxzip-system-colors") === "true"; } catch { return false; }
  });
  useEffect(() => { try { localStorage.setItem("fluxzip-system-colors", String(systemColors)); } catch { /* optional preference */ } }, [systemColors]);

  const [system, setSystem] = useState<SystemInfo>({
    version: "0.5.1",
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
  const [draft,setDraft]=useState(newCompressDraft);
  const [selectionSources,setSelectionSources]=useState<{source:string;staged:string[]}[]>([]);
  const lastCompressionPath=useRef<string|null>(null);
  const [conflict,setConflict]=useState<ArchiveConflict|null>(null);
  const [lastExtract,setLastExtract]=useState<{include:string[];path:string}|null>(null);
  const compressInFlight=useRef(false);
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
  const [showSettings,setShowSettings]=useState(false);
  const [nativePalette,setNativePalette]=useState<{light:Record<string,string>;dark:Record<string,string>}|null>(null);
  const [files, setFiles] = useState<FileMode | null>(()=>!preview&&android&&preferredStart==="files"?"browse":null);
  const [browserPath,setBrowserPath] = useState<string|null>(null);
  const openFiles=(mode:FileMode,path:string|null=null)=>{setBrowserPath(path??(mode==="compress"?lastCompressionPath.current:null));setFiles(mode);};
  const [destination, setDestination] = useState<string[] | null>(null);
  const [extractPath, setExtractPath] = useState("");
  const [extractError, setExtractError] = useState("");
  const [archivePassword, setArchivePassword] = useState("");
  const [secretPrompt,setSecretPrompt] = useState<{path:string;wrong:boolean;extractImmediately?:boolean}|null>(null);
  const [secret,setSecret] = useState("");
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateChecking, setUpdateChecking] = useState(false);
  const [updateDismissed, setUpdateDismissed] = useState(false);
  const [updateMessage, setUpdateMessage] = useState<string | null>(null);
  const [copiedSha, setCopiedSha] = useState(false);
  const runUpdateCheck = async (force = false) => {
    setUpdateChecking(true);
    if (force) setUpdateMessage(null);
    const res = await checkForUpdates(system.version, system.os, force);
    setUpdateChecking(false);
    if (res.update) {
      setUpdateInfo(res.update);
      if (force) setUpdateDismissed(false);
      setUpdateMessage(null);
    } else if (force) {
      setUpdateMessage(
        res.error
          ? sv ? `Kunde inte söka uppdatering (${res.error})` : `Could not check updates (${res.error})`
          : sv ? `Du har senaste versionen (${system.version})` : `Up to date (${system.version})`,
      );
      window.setTimeout(() => setUpdateMessage(null), 4000);
    }
  };
  const fullFormats = !android && system.hasSevenzip;
  const reset = () => {
    setInputs(preview?DEMO_INPUTS:[]);setSelectionSources([]);lastCompressionPath.current=null;if(android){setListing(null);void clearStagedInputs().catch(()=>{});}
    setDraft(newCompressDraft());setConflict(null);setLastExtract(null);setArchivePassword("");setView("start");
    setBrowserPath(null);setFiles(!preview&&preferredStart==="files"?"browse":null);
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
      if(showSettings)setShowSettings(false);
      else if (files) {if(window.dispatchEvent(new Event("fluxzip:fileBack",{cancelable:true})))setFiles(null);}
      else if (conflict) setConflict(null);
      else if (secretPrompt) setSecretPrompt(null);
      else if (destination) setDestination(null);
      else if(view==="compress"){
        const handled=!window.dispatchEvent(new Event("fluxzip:wizardBack",{cancelable:true}));
        if(!handled)reset();
      } else if(view==="operation"&&!running&&opState?.status==="error")retryOperation();
      else if (!running && view !== "start") reset();
    };
    window.addEventListener("fluxzip:back",back);
    window.addEventListener("popstate",back);
    let disposed=false;
    let unregister:(()=>Promise<void>)|undefined;
    if(android&&(showSettings||files||secretPrompt||destination||conflict||view!=="start")){
      import("@tauri-apps/api/core").then(({addPluginListener})=>addPluginListener("app","back-button",back)).then(listener=>{
        if(disposed)void listener.unregister();else unregister=()=>listener.unregister();
      }).catch(()=>{});
    }
    return () => {disposed=true;void unregister?.();window.removeEventListener("fluxzip:back",back);window.removeEventListener("popstate",back);};
  }, [files,destination,secretPrompt,conflict,view,running,showSettings,opState,lastExtract,listing]);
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
    if(android){const refresh=()=>getAndroidPalette().then(p=>setNativePalette(p)).catch(()=>{});void refresh();const media=window.matchMedia("(prefers-color-scheme: dark)");window.addEventListener("focus",refresh);media.addEventListener("change",refresh);return()=>{window.removeEventListener("focus",refresh);media.removeEventListener("change",refresh);};}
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
  const addInputs = async (paths: string[], mode:FileMode|null=files, append=false) => {
    if (!paths.length) return;
    if(android){
      const existing=mode==="browse"?[]:selectionSources;
      const wanted=[...new Set(append?[...existing.map(x=>x.source),...paths]:paths)];
      const sources:typeof selectionSources=[];
      for(const path of wanted){const previous=existing.find(x=>x.source===path);sources.push(previous??{source:path,staged:await stage([path])});}
      const summaries=await inspectInputs([...new Set(sources.flatMap(x=>x.staged))]);
      if(!summaries.length)throw Error(sv?"Kunde inte läsa urvalet.":"Cannot read selection.");
      setSelectionSources(sources);setInputs(summaries);
      if(mode==="browse")setDraft(newCompressDraft());
      setView("compress");return;
    }
    const summaries = await inspectInputs(await stage(paths));
    if (!summaries.length) throw Error(sv ? "Kunde inte läsa urvalet." : "Cannot read selection.");
    setInputs(prev=>{const current=append&&mode!=="browse"?prev:[];const seen=new Set(current.map(p=>p.path));return [...current,...summaries.filter(x=>!seen.has(x.path))];});
    if(mode==="browse")setDraft(newCompressDraft());
    setView("compress");
  };

  const handleOpenArchive = async (explicitPath?: string, password?: string, extractImmediately=false) => {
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
      if(extractImmediately)beginExtract([]);
    } catch (err) {
      const code=typeof err==="object"&&err&&"code" in err?String(err.code):"";
      if(code==="password_required"||code==="wrong_password"){
        setSecretPrompt({path:target,wrong:code==="wrong_password",extractImmediately});setSecret("");return;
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

  // Native associations override the preferred startup screen.
  useEffect(()=>{
    if(preview||android)return;
    let active=true;
    startupArchive.current??=lookupStartupArchive(()=>import("@tauri-apps/api/core").then(({invoke})=>invoke<string|null>("take_startup_archive")));
    void startupArchive.current.then(async path=>{
      if(!active)return;
      const target=resolveStartup(true,preferredStart,path);
      if(target.kind==="archive-file")await handleOpenArchive(target.path);
      else if(target.kind==="files"){setBrowserPath(null);setFiles("browse");}
    }).catch(error=>{
      if(!active)return;
      setOpState({status:"error",mode:"test",message:sv?`Kunde inte öppna startvyn: ${String(error)}`:`Could not open startup view: ${String(error)}`});setView("operation");
    }).finally(()=>{if(active)setStartupPending(false);});
    return()=>{active=false;};
  },[]);
  useEffect(()=>{
    if(!isTauri()||android||view!=="start"||startupPending||reading||(files&&files!=="browse")||showSettings||conflict||secretPrompt||destination)return;
    let disposed=false;
    let off:(()=>void)|undefined;
    import("@tauri-apps/api/webview").then(({getCurrentWebview})=>getCurrentWebview().onDragDropEvent(({payload})=>{
      if(disposed||payload.type!=="drop"||document.querySelectorAll("dialog[open]").length>(files==="browse"?1:0))return;
      const paths=payload.paths;
      if(!paths.length)return;
      setFiles(null);
      if(paths.length===1&&isArchiveExtension(paths[0]))void select(()=>handleOpenArchive(paths[0]));
      else void select(()=>addInputs(paths));
    })).then(unlisten=>{if(disposed)unlisten();else off=unlisten;}).catch(()=>{});
    return()=>{disposed=true;off?.();};
  },[view,system.hasSevenzip,startupPending,reading,files,showSettings,conflict,secretPrompt,destination]);
  const isCollision=(err:unknown)=>typeof err==="object"&&err!==null&&"code" in err&&["already_exists","destination_exists"].includes(String(err.code));
  const errorMessage=(err:unknown)=>typeof err==="object"&&err!==null&&"message" in err?String(err.message):String(err);
  const inspectCollision=async(req:CompressRequest)=>{
    const check=await checkCompressDestination(req);
    // Native filesystem is authoritative; never invent eligibility for replacement.
    return {...check,suggestedOutput:check.suggestedOutput||numberedName(req.output)};
  };
  const handleStartCompress = async (req:CompressRequest):Promise<void>=>{
    if(compressInFlight.current)return;
    compressInFlight.current=true;
    try{
      const check=await inspectCollision(req);
      if(check.exists){setConflict({request:req,check});return;}
      // A file can appear between preflight and compression. Backend must refuse overwrite unless explicitly confirmed.
      await performCompression({...req,overwrite:"error",keepBoth:false});
    }catch(err){
      setOpState({status:"error",mode:"compress",message:errorMessage(err)});setView("operation");
    }finally{compressInFlight.current=false;}
  };
  const resolveConflict=async(action:"rename"|"both"|"replace",newName?:string)=>{
    if(!conflict||compressInFlight.current)return;
    const req=conflict.request;setConflict(null);
    if(action==="rename"&&newName){const output=req.output.slice(0,req.output.length-baseName(req.output).length)+newName;setDraft(prev=>({...prev,outputPath:output}));await handleStartCompress({...req,output,overwrite:"error",keepBoth:false});return;}
    compressInFlight.current=true;
    try{await performCompression({...req,overwrite:action==="replace"?"overwrite":"error",keepBoth:action==="both"});}finally{compressInFlight.current=false;}
  };
  const performCompression = async (req: CompressRequest) => {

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
      if(isCollision(err)||/Destination already exists/i.test(errorMessage(err))){
        // Race or a provider collision discovered during actual writing. Keep all draft settings.
        const check=await inspectCollision(req).catch(()=>({exists:true,suggestedOutput:numberedName(req.output),canReplace:false,checkable:false}));
        setOpState(null);setView("compress");setConflict({request:req,check:{...check,exists:true}});return;
      }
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
    setLastExtract({include,path:dest});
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

  const retryOperation=()=>{
    if(opState?.mode==="compress"){setView("compress");return;}
    if(opState?.mode==="extract"&&listing&&lastExtract){setView("archive");setExtractPath(lastExtract.path);setExtractError("");setDestination(lastExtract.include);return;}
    if(listing)setView("archive");else reset();
  };

  const paletteStyle:CSSProperties = {};
  if(android&&systemColors&&nativePalette){const activePalette=isCurrentlyDark?nativePalette.dark:nativePalette.light;for(const [role,value] of Object.entries(activePalette??{})){if(/^#[0-9a-f]{6}$/i.test(value))(paletteStyle as Record<string,string>)[`--dynamic-${role}`]=value;}}
  return (
    <div style={paletteStyle} className={`app-shell ${android || system.os === "android" ? "android" : system.os === "windows" ? "windows" : system.os === "macos" ? "cutefish macos" : "cutefish linux"}`}>
      {android&&showSettings&&<dialog className="file-dialog md-settings" ref={el=>{if(el&&!el.open){el.showModal();el.querySelector<HTMLElement>("h2")?.focus();}}} onCancel={e=>{e.preventDefault();setShowSettings(false);}} aria-label={sv?"Inställningar":"Settings"}>
        <header className="md-screen-bar"><button className="icon-btn" aria-label={sv?"Tillbaka":"Back"} onClick={()=>setShowSettings(false)}><Icon name="arrowLeft" size={24}/></button><h2 tabIndex={-1}>{sv?"Inställningar":"Settings"}</h2></header>
        <div className="md-settings-body">
          {!preview&&<StartPreferenceSelect sv={sv} value={preferredStart} onChange={changeStartPreference}/>}
          <h3>{sv?"Utseende":"Appearance"}</h3>
          {([['system',sv?"Systemets tema":"System default"],['light',sv?"Ljust":"Light"],['dark',sv?"Mörkt":"Dark"]] as const).map(([v,label])=><label key={v} className="md-radio-row"><span>{label}</span><input type="radio" name="theme" checked={theme===v} onChange={()=>setTheme(v)}/></label>)}
          <label className="md-switch-row"><span className="md-list-copy"><strong>{sv?"Systemets färger":"System colors"}</strong><small>{sv?"Följ bakgrundsbildens färgpalett på Android 12+":"Use Android 12+ wallpaper colors"}</small></span><input type="checkbox" role="switch" checked={systemColors} onChange={e=>setSystemColors(e.target.checked)} aria-label={sv?"Systemets färger":"System colors"}/></label>
          <h3>{sv?"Språk":"Language"}</h3>
          {([['sv','Svenska'],['en','English']] as const).map(([v,label])=><label key={v} className="md-radio-row"><span>{label}</span><input type="radio" name="language" checked={lang===v} onChange={()=>setLang(v)}/></label>)}
          <h3>{sv?"Lagring":"Storage"}</h3><button className="md-setting-row" onClick={()=>requestStorageAccess().catch(()=>{})}><Icon name="folder" size={22}/><span><strong>{sv?"Filbehörigheter":"File permissions"}</strong><small>{sv?"Öppna Androids systeminställningar":"Open Android system settings"}</small></span><Icon name="chevronRight" size={20}/></button>
          <h3>{sv?"Om FluxFiles":"About FluxFiles"}</h3><div className="md-setting-row"><Icon name="info" size={22}/><span><strong>FluxFiles {system.version}</strong><small>ZIP · 7z · TAR.ZST</small></span></div>
          <ReferenceBenchmarks sv={sv}/>
        </div>
      </dialog>}
      {files && <Files key={files} sv={sv} mode={files} downloadReviewAvailable={system.os==="linux"&&system.downloadReviewAvailable===true} webdavReviewAvailable={system.os==="linux"&&system.webdavReviewAvailable===true} startPreference={preview?undefined:preferredStart} onStartPreferenceChange={changeStartPreference} fullFormats={fullFormats} initialPath={browserPath} initialSelected={files==="compress"?(android?selectionSources.map(x=>x.source):inputs.map(x=>x.path)):[]} onDirectoryChange={p=>{if(files==="compress")lastCompressionPath.current=p;}} close={() => setFiles(null)}
        open={path => { setFiles(null); select(() => handleOpenArchive(path)); }}
        extract={path => { setFiles(null); select(() => handleOpenArchive(path,undefined,true)); }}
        add={paths => { setFiles(null); select(() => addInputs(paths,files)); }}
        system={folder => {
          setFiles(null);
          select(async () => {
            if (folder) {
              const dir = await pickFolder();
              if (dir) await addInputs([dir],files,true);
            } else await addInputs(await pickFiles(true),files,true);
          });
        }}
      />}
      {conflict&&<ArchiveConflictDialog sv={sv} conflict={conflict} onCancel={()=>setConflict(null)} onRename={name=>void resolveConflict("rename",name)} onKeepBoth={()=>void resolveConflict("both")} onReplace={()=>void resolveConflict("replace")}/>}
      {secretPrompt&&<dialog className={`file-dialog destination ${android?"md-dialog md-password-dialog":""}`} ref={el=>{if(el&&!el.open)el.showModal();}} onCancel={e=>{e.preventDefault();setSecretPrompt(null);}}>
        <h2>{t.passwordPromptTitle}</h2><p>{secretPrompt.wrong?(sv?"Fel lösenord, försök igen.":"Wrong password, try again."):t.passwordPromptDesc}</p>
        <form onSubmit={e=>{e.preventDefault();if(secret){const {path,extractImmediately}=secretPrompt;setSecretPrompt(null);void select(()=>handleOpenArchive(path,secret,extractImmediately));}}}>
          <input type="password" className="text-input" value={secret} onChange={e=>setSecret(e.target.value)} aria-label={t.passwordLabel} autoFocus/>
          <div className="op-actions"><button type="button" className="btn ghost" onClick={()=>setSecretPrompt(null)}>{t.cancelBtn}</button><button type="submit" className="btn primary" disabled={!secret}>{t.confirmBtn}</button></div>
        </form>
      </dialog>}
      {destination && <dialog className={`file-dialog destination ${android?"md-dialog md-extract-dialog":""}`} ref={el => {if (el && !el.open) {el.showModal();if(android)el.querySelector<HTMLElement>("h2")?.focus();}}}
        onCancel={e=>{e.preventDefault();setDestination(null);}}>
        <div className="file-head"><h2 tabIndex={-1}>{sv ? "Packa upp till" : "Extract to"}</h2><button className="icon-btn" onClick={()=>setDestination(null)} aria-label={sv?"Stäng":"Close"}><Icon name="x"/></button></div>
        <p>{destination.length ? `${destination.length} ${t.entriesCount}` : sv ? "Alla poster i arkivet" : "All archive entries"}</p>
        {android?<div className="md-destination-options" role="radiogroup" aria-label={sv?"Destination":"Destination"}>
          <button role="radio" className={`md-format-row ${extractPath==="downloads"?"selected":""}`} aria-checked={extractPath==="downloads"} onClick={()=>setExtractPath("downloads")}><Icon name="download" size={22}/><span className="md-list-copy"><strong>{sv?"Hämtade filer":"Downloads"}</strong><small>{sv?"Android 11+: filer direkt. Mappar och äldre Android kan kräva systemväljaren":"Android 11+: flat files directly. Folders and older Android may need the system picker"}</small></span><span className="md-radio-visual"/></button>
          <button role="radio" className={`md-format-row ${extractPath&&extractPath!=="downloads"?"selected":""}`} aria-checked={!!extractPath&&extractPath!=="downloads"} onClick={selectExtractPath}><Icon name="folder" size={22}/><span className="md-list-copy"><strong>{sv?"Välj destinationsmapp":"Choose destination folder"}</strong></span><span className="md-radio-visual"/></button>
        </div>:<button className="btn secondary" onClick={selectExtractPath}><Icon name="folder"/>{sv ? "Välj destinationsmapp" : "Choose destination folder"}</button>}
        {android?<output className="destination-name">{extractPath.startsWith("tree/") ? (sv?"Vald systemmapp":"Selected system folder") : extractPath === "downloads" ? (sv?"Hämtade filer":"Downloads") : extractPath || (sv?"Ingen mapp vald":"No folder selected")}</output>:
          <div className="field"><label htmlFor="extract-path">{sv?"Destinationssökväg":"Destination path"}</label><input id="extract-path" type="text" className="text-input" value={extractPath} onChange={e=>setExtractPath(e.target.value)} placeholder={sv?"Fullständig sökväg":"Absolute path"}/></div>}
        {listing?.encrypted && <label>{t.passwordLabel}<input type="password" className="text-input" value={archivePassword} onChange={e=>setArchivePassword(e.target.value)}/></label>}
        {extractError && <p role="alert">{extractError}</p>}
        <div className="op-actions"><button className="btn ghost" onClick={() => setDestination(null)}>{t.cancelBtn}</button>
          <button className="btn primary" disabled={android?!extractPath:!/^(?:\/|[A-Za-z]:[\\/]|\\\\)/.test(extractPath)} onClick={()=>{setDestination(null);void handleExtract(destination,extractPath);}}><Icon name="download"/>{sv?"Packa upp":"Extract"}</button></div>
      </dialog>}
      {(reading||startupPending) && <div className="read-overlay" role="status"><div>
        <span className="md-loading-spinner" aria-hidden="true"/>{startupPending?(sv?"Öppnar startvyn…":"Opening startup view…"):(sv?"Läser filer…":"Reading files…")}<progress />
      </div></div>}
      <header className="app-header" ref={element=>{if(element)element.inert=startupPending;}}>
        <button className="brand" disabled={running} onClick={reset}>
          <img className="brand-app-icon" src="./fluxzip-icon.svg" alt="" aria-hidden="true"/>
          <span className="brand-text">
            <strong>FluxFiles</strong>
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
            disabled={running} onClick={() => !inputs.length?openFiles("compress"):setView("compress")}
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
          {!android&&<AdvancedSearchLauncher sv={sv} disabled={running} os={system.os}/>}
          {!android&&<DuplicateFinderLauncher sv={sv} disabled={running} os={system.os}/>}
          {!android&&<CleanDiskLauncher sv={sv} disabled={running} os={system.os}/>}
          {!android&&<FluxProtectLauncher sv={sv} disabled={running} os={system.os}/>}
          {!android&&<PdfPagesLauncher sv={sv} disabled={running} os={system.os}/>}
        </nav>

        <div className="header-controls">
          {android?<button className="ctrl-btn icon-only" onClick={()=>setShowSettings(true)} aria-label={sv?"Inställningar":"Settings"} title={sv?"Inställningar":"Settings"}><Icon name="settings" size={23}/></button>:<>
          {preview && <span className="preview-chip">{t.demoBadge}</span>}
          <button
            className="ctrl-btn"
            onClick={() => { void runUpdateCheck(true); }}
            disabled={updateChecking}
            title={sv ? "Sök uppdateringar på GitHub" : "Check GitHub for updates"}
            aria-label={sv ? "Sök uppdateringar" : "Check for updates"}
          >
            <Icon name="download" size={14} />
            <span className="mono">v{system.version}</span>
          </button>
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
          </>}
        </div>
      </header>

      <main className="app-main" ref={element=>{if(element)element.inert=startupPending;}}>
        {updateMessage && (
          <div className="update-toast" role="status">
            <Icon name="check" size={14} />
            <span>{updateMessage}</span>
          </div>
        )}
        {updateInfo && !updateDismissed && (
          <div className="update-banner" role="status">
            <div className="update-banner-copy">
              <strong>
                {sv
                  ? `Ny version tillgänglig: ${updateInfo.tag}${updateInfo.prerelease ? " (förhandsversion)" : ""}`
                  : `Update available: ${updateInfo.tag}${updateInfo.prerelease ? " (pre-release)" : ""}`}
              </strong>
              <span>
                {updateInfo.asset
                  ? `${updateInfo.asset.name} (${Math.max(1, Math.round(updateInfo.asset.size / 1024 / 1024))} MB)`
                  : updateInfo.name}
              </span>
              {system.os === "linux" && updateInfo.asset && /\.deb$/i.test(updateInfo.asset.name) && (
                <small>{sv ? "Systempaket – kan kräva administratörsrättigheter." : "System package – may require administrator privileges."}</small>
              )}
              {system.os === "linux" && updateInfo.asset && /linux-x64-portable\.tar\.gz$/i.test(updateInfo.asset.name) && (
                <small>{sv ? "Portabelt paket – packa upp i din egen mapp. Befintliga systemberoenden krävs." : "Portable package – extract into your own folder. Existing system dependencies required."}</small>
              )}
              {updateInfo.sha256 && (
                <div className="update-sha-row">
                  <code className="mono" title={`SHA256: ${updateInfo.sha256}`}>
                    SHA256: {updateInfo.sha256.slice(0, 12)}…{updateInfo.sha256.slice(-8)}
                  </code>
                  <button
                    className="update-sha-copy"
                    type="button"
                    onClick={() => {
                      void navigator.clipboard?.writeText(updateInfo.sha256!).then(() => {
                        setCopiedSha(true);
                        window.setTimeout(() => setCopiedSha(false), 2000);
                      }).catch(() => {});
                    }}
                  >
                    {copiedSha ? (sv ? "Kopierad" : "Copied") : (sv ? "Kopiera" : "Copy")}
                  </button>
                  {updateInfo.asset && verifyCommandForOs(system.os, updateInfo.asset.name) && (
                    <code className="mono update-verify-cmd">
                      {verifyCommandForOs(system.os, updateInfo.asset.name)}
                    </code>
                  )}
                  {updateInfo.checksumsUrl && (
                    <button
                      className="update-sha-copy"
                      type="button"
                      onClick={() => { void openExternalUrl(updateInfo.checksumsUrl!); }}
                    >
                      SHA256SUMS.txt
                    </button>
                  )}
                </div>
              )}
            </div>
            <div className="update-banner-actions">
              <button
                className="btn primary small"
                onClick={() => { void openExternalUrl(updateInfo.asset?.browser_download_url ?? updateInfo.url); }}
              >
                <Icon name="download" size={14} />
                {updateInfo.asset ? (sv ? "Hämta" : "Download") : (sv ? "Visa release" : "View release")}
              </button>
              <button
                className="btn ghost small"
                onClick={() => { void openExternalUrl(updateInfo.url); }}
              >
                {sv ? "Nyheter" : "Notes"}
              </button>
              <button
                className="icon-btn"
                onClick={() => setUpdateDismissed(true)}
                aria-label={sv ? "Stäng" : "Dismiss"}
              >
                <Icon name="x" size={15} />
              </button>
            </div>
          </div>
        )}
        {view === "start" && (
          <StartView
            t={t}
            system={system}
            isPreview={preview}
            sv={sv}
            startPreference={preview?undefined:preferredStart}
            onStartPreferenceChange={changeStartPreference}
            onBrowse={()=>openFiles("browse")}
            onCreate={() => preview?setView("compress"):openFiles("compress")}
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
            draft={draft} setDraft={setDraft}
            onBack={()=>openFiles("compress")}
          /></Workflow>
        )}

        {view === "archive" && listing && (
          <ArchiveView
            sv={sv}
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
            cpuCores={system.cpuCores}
            hardware={system.hardware}
            showHardware={system.os === "linux"}
            onCancel={() => {
              cancelOperation().catch(() => {});
            }}
            onDone={reset}
            onRetry={retryOperation}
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
