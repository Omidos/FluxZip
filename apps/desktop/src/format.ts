export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit + 1 < units.length) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${bytes} B` : `${value.toFixed(1)} ${units[unit]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return "0 MB/s";
  const mb = bytesPerSec / (1024 * 1024);
  if (mb >= 1000) return `${(mb / 1024).toFixed(2)} GB/s`;
  return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB/s`;
}

export function formatEta(seconds: number | null, fallback: string): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return fallback;
  if (seconds < 60) return `${Math.ceil(seconds)} s`;
  const m = Math.floor(seconds / 60);
  const s = Math.ceil(seconds % 60);
  return `${m} min ${s.toString().padStart(2, "0")} s`;
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}

export function isArchiveExtension(path: string): boolean {
  const lower = path.toLowerCase();
  return [
    ".zip", ".zipx", ".zip.001",
    ".7z", ".7z.001",
    ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".tzst",
    ".rar", ".iso", ".wim", ".cab", ".gz", ".xz", ".bz2", ".zst",
  ].some((ext) => lower.endsWith(ext));
}

export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}
