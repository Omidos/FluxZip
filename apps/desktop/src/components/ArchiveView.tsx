import { useMemo, useState } from "react";
import { baseName, formatBytes } from "../format";
import type { Messages } from "../i18n";
import type { ArchiveListing } from "../types";
import { Icon } from "./Icon";
import { android } from "../api";

interface ArchiveViewProps {
  t: Messages;
  sv: boolean;
  listing: ArchiveListing;
  onBack: () => void;
  onTest: () => void;
  onExtract: (include: string[]) => void;
}

export function ArchiveView({
  t,
  sv,
  listing,
  onBack,
  onTest,
  onExtract,
}: ArchiveViewProps) {
  const [query, setQuery] = useState("");
  const [mobileSearch,setMobileSearch]=useState(false);
  const [mobileMenu,setMobileMenu]=useState(false);
  const [selecting,setSelecting]=useState(false);
  const [expanded,setExpanded]=useState<string|null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return listing.entries;
    return listing.entries.filter((e) => e.path.toLowerCase().includes(q));
  }, [listing.entries, query]);

  const toggle = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const ratioTotal =
    listing.total_uncompressed > 0
      ? ((listing.total_compressed / listing.total_uncompressed) * 100).toFixed(1)
      : "—";

  if(android)return <section className="md-archive-screen">
    <header className="md-screen-bar"><button className="icon-btn" onClick={onBack} aria-label={t.backBtn}><Icon name="arrowLeft" size={23}/></button><div className="md-screen-heading"><h2 title={listing.path}>{selected.size?`${selected.size} ${sv?"markerade":"selected"}`:baseName(listing.path)}</h2><p>{listing.entries.length} {t.entriesCount} · {formatBytes(listing.total_uncompressed)}</p></div><button className="icon-btn" aria-label={sv?"Sök":"Search"} aria-expanded={mobileSearch} onClick={()=>{setMobileSearch(!mobileSearch);if(mobileSearch)setQuery("");}}><Icon name="search" size={23}/></button><button className="icon-btn" aria-label={sv?"Alternativ":"Options"} aria-expanded={mobileMenu} onClick={()=>setMobileMenu(!mobileMenu)}><Icon name="more" size={23}/></button></header>
    {mobileSearch&&<div className="mobile-search"><Icon name="search"/><input autoFocus className="text-input" value={query} onChange={e=>setQuery(e.target.value)} aria-label={t.searchPlaceholder} placeholder={t.searchPlaceholder}/><button className="icon-btn" onClick={()=>{setQuery("");setMobileSearch(false);}} aria-label={sv?"Stäng sökning":"Close search"}><Icon name="x"/></button></div>}
    {mobileMenu&&<><button className="mobile-menu-backdrop" onClick={()=>setMobileMenu(false)} aria-label={sv?"Stäng alternativ":"Close options"}/><section className="mobile-file-menu"><button onClick={()=>{setMobileMenu(false);onTest()}}><Icon name="shield"/>{t.testIntegrity}</button><button onClick={()=>{setMobileMenu(false);setSelecting(true);setSelected(new Set(filtered.map(e=>e.path)))}}><Icon name="select"/>{sv?"Markera alla":"Select all"}</button><button onClick={()=>{setMobileMenu(false);setSelecting(!selecting);if(selecting)setSelected(new Set())}}><Icon name="select"/>{selecting?(sv?"Avsluta markering":"Exit selection"):(sv?"Markera poster":"Select entries")}</button></section></>}
    <div className="md-archive-summary"><span>{listing.format.toUpperCase()} · {formatBytes(listing.total_compressed)} · {ratioTotal}%</span>{listing.encrypted&&<span><Icon name="lock" size={16}/> {t.encryptedBadge}</span>}</div>
    <div className="md-archive-list">{filtered.length===0&&<p className="empty-inline">{t.emptyFilter}</p>}{filtered.map(entry=>{const checked=selected.has(entry.path);return <div className={`md-archive-row ${checked?"selected":""}`} key={entry.path}>
      <button className="md-archive-entry" onClick={()=>{if(selecting||selected.size){toggle(entry.path);}else{setExpanded(expanded===entry.path?null:entry.path)}}}><span className="md-list-icon"><Icon name={entry.is_dir?"folder":"file"} size={22}/></span><span className="md-list-copy"><strong title={entry.path}>{entry.path}</strong><small>{entry.is_dir?(sv?"Mapp":"Folder"):formatBytes(entry.uncompressed_size)}{entry.encrypted?` · ${t.encryptedBadge}`:""}</small></span></button>
      {selecting||selected.size>0?<label className="mobile-check"><input type="checkbox" aria-label={entry.path} checked={checked} onChange={()=>toggle(entry.path)}/></label>:<button className="icon-btn" aria-label={(sv?"Markera ":"Select ")+entry.path} onClick={()=>{setSelecting(true);toggle(entry.path)}}><Icon name="select" size={20}/></button>}
      {expanded===entry.path&&<div className="md-entry-detail"><span>{t.colPacked}: {formatBytes(entry.compressed_size)}</span><span>{t.colMethod}: {entry.method}</span>{entry.has_block_index&&<span>{t.blockIndexedBadge}</span>}{entry.modified&&<time>{new Date(entry.modified).toLocaleString(sv?"sv-SE":"en-GB")}</time>}</div>}
    </div>})}</div>
    <footer className="md-bottom-actions">{selected.size>0&&<button className="btn ghost" onClick={()=>{setSelected(new Set());setSelecting(false)}}>{sv?"Rensa":"Clear"}</button>}<button className="btn primary" onClick={()=>onExtract(selected.size?[...selected]:[])}><Icon name="download" size={20}/>{selected.size?`${t.extractSelected} (${selected.size})`:t.extractAll}</button></footer>
  </section>;

  return (
    <div className="panel-view archive-workflow">
      <div className="view-header">
        <div className="archive-title-wrap">
          <h1 title={listing.path}>{baseName(listing.path)}</h1>
          <div className="meta-badges">
            <span className="pill">{listing.engine}</span>
            <span className="pill subtle">
              {listing.entries.length.toLocaleString()} {t.entriesCount}
            </span>
            <span className="pill subtle">
              {formatBytes(listing.total_uncompressed)} → {formatBytes(listing.total_compressed)} ({ratioTotal}%)
            </span>
            {listing.encrypted && (
              <span className="pill warn">
                <Icon name="lock" size={12} />
                {t.encryptedBadge}
              </span>
            )}
          </div>
        </div>
        <button className="btn ghost" onClick={onBack}>
          <Icon name="arrowLeft" size={16} />
          {t.backBtn}
        </button>
      </div>

      <div className="toolbar">
        <div className="search-wrap">
          <Icon name="search" size={15} className="search-icon" />
          <input
            type="search"
            className="search-input"
            placeholder={t.searchPlaceholder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            aria-label={t.searchPlaceholder}
          />
        </div>
        <div className="btn-group">
          <button className="btn secondary" onClick={onTest}>
            <Icon name="shield" size={16} />
            {t.testIntegrity}
          </button>
          {selected.size > 0 && (
            <button
              className="btn secondary"
              onClick={() => onExtract(Array.from(selected))}
            >
              <Icon name="download" size={16} />
              {t.extractSelected} ({selected.size})
            </button>
          )}
          <button className="btn primary" onClick={() => onExtract([])}>
            <Icon name="download" size={16} />
            {t.extractAll}
          </button>
        </div>
      </div>

      <div className="table-card" role="region" aria-label={t.archiveHeading}>
        <table className="archive-table">
          <thead>
            <tr>
              <th className="col-check">
                <input
                  type="checkbox"
                  aria-label="Select all"
                  checked={filtered.length > 0 && selected.size === filtered.length}
                  onChange={(e) =>
                    setSelected(
                      e.target.checked
                        ? new Set(filtered.map((f) => f.path))
                        : new Set(),
                    )
                  }
                />
              </th>
              <th scope="col">{t.colName}</th>
              <th scope="col" className="num">{t.colSize}</th>
              <th scope="col" className="num col-packed">{t.colPacked}</th>
              <th scope="col" className="num">{t.colRatio}</th>
              <th scope="col">{t.colMethod}</th>
            </tr>
          </thead>
          <tbody>
            {filtered.length === 0 ? (
              <tr>
                <td colSpan={6} className="empty-table">
                  {t.emptyFilter}
                </td>
              </tr>
            ) : (
              filtered.map((entry) => {
                const ratio =
                  !entry.is_dir && entry.uncompressed_size > 0 && entry.compressed_size > 0
                    ? `${((entry.compressed_size / entry.uncompressed_size) * 100).toFixed(0)}%`
                    : "—";
                return (
                  <tr
                    key={entry.path}
                    className={selected.has(entry.path) ? "row-selected" : undefined}
                    onClick={() => toggle(entry.path)}
                  >
                    <td className="col-check">
                      <input
                        type="checkbox"
                        checked={selected.has(entry.path)}
                        onChange={() => toggle(entry.path)}
                        onClick={(e) => e.stopPropagation()}
                        aria-label={entry.path}
                      />
                    </td>
                    <td className="col-name" title={entry.path}>
                      <span className="name-cell">
                        <Icon
                          name={entry.is_dir ? "folder" : "file"}
                          size={15}
                          className="row-icon"
                        />
                        <span className="truncate">{entry.path}</span>
                        {entry.encrypted && (
                          <span className="mini-badge warn" title={t.encryptedBadge}>
                            <Icon name="lock" size={11} />
                          </span>
                        )}
                        {entry.has_block_index && (
                          <span className="mini-badge teal" title={t.blockIndexedBadge}>
                            {t.blockIndexedBadge}
                          </span>
                        )}
                      </span>
                    </td>
                    <td className="num mono">
                      {entry.is_dir ? "—" : formatBytes(entry.uncompressed_size)}
                    </td>
                    <td className="num mono col-packed">
                      {entry.is_dir ? "—" : formatBytes(entry.compressed_size)}
                    </td>
                    <td className="num mono">{ratio}</td>
                    <td className="method-cell">{entry.method}</td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
