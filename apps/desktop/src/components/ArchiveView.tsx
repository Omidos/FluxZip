import { useMemo, useState } from "react";
import { baseName, formatBytes } from "../format";
import type { Messages } from "../i18n";
import type { ArchiveListing } from "../types";
import { Icon } from "./Icon";

interface ArchiveViewProps {
  t: Messages;
  listing: ArchiveListing;
  onBack: () => void;
  onTest: () => void;
  onExtract: (include: string[]) => void;
}

export function ArchiveView({
  t,
  listing,
  onBack,
  onTest,
  onExtract,
}: ArchiveViewProps) {
  const [query, setQuery] = useState("");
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
