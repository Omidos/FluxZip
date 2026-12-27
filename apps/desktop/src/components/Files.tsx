import { useCallback, useEffect, useRef, useState } from "react";
import { android, isTauri, pickFolder } from "../api";
import { baseName, formatBytes, isArchiveExtension } from "../format";
import type { InputSummary } from "../types";
import { Icon } from "./Icon";

export type FileMode = "browse" | "compress" | "open";
interface Directory {
  path: string;
  parent: string | null;
  entries: InputSummary[];
  access: boolean;
  api: number;
}

export function Files({ sv, mode, close, add, open, system }: {
  sv: boolean;
  mode: FileMode;
  close: () => void;
  add: (paths: string[]) => void;
  open: (path?: string) => void;
  system: (folder: boolean) => void;
}) {
  const [dir, setDir] = useState<Directory>();
  const [selected, setSelected] = useState<string[]>([]);
  const [search, setSearch] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const seq = useRef(0);
  const dialog = useRef<HTMLDialogElement>(null);
  const load = useCallback(async (path: string | null = null) => {
    const id = ++seq.current;
    setLoading(true);
    setError("");
    try {
      if (!isTauri()) return;
      const { invoke } = await import("@tauri-apps/api/core");
      const next = await invoke<Directory>("browse_files", { path });
      if (id !== seq.current) return;
      setDir(next);
      setSearch("");
      setSelected([]);
    } catch (e) {
      if (id === seq.current && !String(e).startsWith("cancelled")) setError(String(e));
    } finally {
      if (id === seq.current) setLoading(false);
    }
  }, []);
  useEffect(() => {
    const el = dialog.current!;
    el.showModal();
    load();
    return () => { el.close(); };
  }, [load]);
  const toggle = (path: string) => setSelected(prev =>
    prev.includes(path) ? prev.filter(p => p !== path) : [...prev, path]);
  const rows = dir?.entries.filter(e => (mode !== "open" || e.isDir || isArchiveExtension(e.name)) &&
    e.name.toLowerCase().includes(search.toLowerCase())) ?? [];
  const title = mode === "open" ? (sv ? "Öppna arkiv" : "Open archive")
    : mode === "compress" ? (sv ? "Välj filer eller mapp" : "Select files or folder")
    : (sv ? "Filhanterare" : "File manager");
  const download = sv ? "Hämtade filer" : "Downloads";
  return <dialog className="file-dialog" ref={dialog} onCancel={close} aria-label={title}>
    <div className="file-head"><h2>{title}</h2>
      <button className="icon-btn" onClick={close} aria-label={sv ? "Stäng" : "Close"}><Icon name="x" /></button>
    </div>
    <div className="file-shortcuts">
      <button className="btn secondary" onClick={() => mode === "open" ? open() : system(false)}>
        <Icon name="file"/>{mode === "open" ? (sv ? "Välj arkiv" : "Choose archive") : (sv ? "Filer" : "Files")}
      </button>
      {mode !== "open" && <button className="btn secondary" onClick={() => system(true)}>
        <Icon name="folder"/>{sv ? "Mapp" : "Folder"}
      </button>}
      {mode === "browse" && <button className="btn secondary" onClick={() => open()}><Icon name="archive"/>{sv ? "Öppna arkiv" : "Open archive"}</button>}
      {!android && isTauri() && <button className="btn ghost" onClick={async () => {
        const path = await pickFolder();
        if (path) load(path);
      }}>{sv ? "Byt plats" : "Location"}</button>}
    </div>
    {android && !dir?.access && !loading && <div className="access-info">
      <strong>{download}</strong>
      <p>{sv ? "Välj enskilda filer med Androids filväljare. Du kan spara och packa upp i Hämtade filer utan att först skapa en mapp."
        : "Use Android’s picker for individual files. You can save and extract in Downloads without creating a folder."}</p>
      <button className="btn primary" onClick={() => load("choose")}>
        <Icon name="folder"/>{sv ? "Bläddra i en mapp" : "Browse a folder"}
      </button>
      {dir && dir.api >= 30 && <small>{sv ? "Android låter dig välja filer i Download eller en undermapp, men inte hela Download." :
        "Android lets you select files in Downloads or a subfolder, but not the entire Downloads folder."}</small>}
    </div>}
    {error && <p role="alert">{error}</p>}
    {loading && <progress/>}
    {dir?.access && <>
      {android ? <button className="btn ghost" onClick={() => load("choose")}>{sv ? "Byt mapp" : "Change folder"}</button> :
      <div className="file-shortcuts">
        <button className="btn ghost" onClick={() => load("home")}><Icon name="folder"/>{sv ? "Lagring" : "Storage"}</button>
        <button className="btn ghost" onClick={() => load()}><Icon name="download"/>{download}</button>
      </div>}
      <div className="file-crumb">
        <button className="icon-btn" disabled={!dir.parent} aria-label={sv ? "Upp en nivå" : "Up"} onClick={() => load(dir.parent)}><Icon name="arrowLeft"/></button>
        <strong title={dir.path}>{baseName(dir.path)}</strong>
        <input type="search" className="text-input" value={search} onChange={e => setSearch(e.target.value)} placeholder={sv ? "Sök här" : "Search"}/>
      </div>
      <div className="file-list" key={dir.path}>
        {!rows.length && <p>{sv ? "Inga träffar" : "No results"}</p>}
        {rows.map(e => {
          const archive = isArchiveExtension(e.name) && mode !== "compress";
          return <div key={e.path} className="file-item">
            <button onClick={() => e.isDir ? load(e.path) : archive ? open(e.path) : toggle(e.path)}>
              <Icon name={e.isDir ? "folder" : archive ? "archive" : "file"} size={22}/>
              <span>{e.name}{!e.isDir && <small>{formatBytes(e.sizeBytes)}</small>}</span>
              {e.isDir && <Icon name="chevronRight"/>}
            </button>
            {mode !== "open" && <label><input type="checkbox" checked={selected.includes(e.path)} onChange={() => toggle(e.path)} aria-label={e.name}/></label>}
          </div>;
        })}
      </div>
      {mode !== "open" && <button className="btn primary" disabled={loading || (!android && !selected.length && !dir.parent)}
        onClick={() => add(selected.length ? selected : [dir.path])}>
        <Icon name="archive"/>{selected.length
          ? (mode === "browse" ? (sv ? "Komprimera" : "Compress") : (sv ? "Lägg till" : "Add")) + " (" + selected.length + ")"
          : (sv ? "Välj den här mappen" : "Choose this folder")}
      </button>}
    </>}
  </dialog>;
}
