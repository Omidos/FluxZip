import { isTauri } from "./api";

export interface ReleaseAsset {
  name: string;
  browser_download_url: string;
  size: number;
  digest?: string | null;
}

export interface UpdateInfo {
  tag: string;
  version: string;
  name: string;
  url: string;
  publishedAt: string;
  prerelease: boolean;
  notes: string;
  asset: ReleaseAsset | null;
  sha256: string | null;
  checksumsUrl: string | null;
}

export interface UpdateCheckResult {
  checkedAt: number;
  currentVersion: string;
  update: UpdateInfo | null;
  error?: string;
}

const REPO_RELEASES_URL = "https://api.github.com/repos/Omidos/FluxZip/releases?per_page=10";
const CACHE_KEY = "fluxzip-update-check-v2";
const CACHE_TTL_MS = 6 * 60 * 60 * 1000; // 6 hours

interface GitHubRelease {
  tag_name: string;
  name?: string;
  html_url: string;
  published_at?: string;
  prerelease: boolean;
  draft: boolean;
  body?: string;
  assets?: ReleaseAsset[];
}

function parseSemver(input: string): [number, number, number] | null {
  const m = input.trim().replace(/^v/i, "").match(/^(\d+)\.(\d+)\.(\d+)/);
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

export function compareVersions(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return 0;
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return pa[i] - pb[i];
  }
  return 0;
}

function pickAssetForOs(assets: ReleaseAsset[] | undefined, os: string): ReleaseAsset | null {
  if (!assets || !assets.length) return null;
  const matchers: Record<string, RegExp[]> = {
    linux: [/amd64\.deb$/i, /linux-x64-portable\.tar\.gz$/i, /linux-x64$/i],
    windows: [/x64-setup\.exe$/i, /windows-x64\.exe$/i],
    macos: [/universal\.dmg$/i, /macos-universal$/i],
    android: [/android-arm64\.apk$/i, /\.apk$/i],
  };
  for (const re of matchers[os] ?? []) {
    const found = assets.find((a) => re.test(a.name));
    if (found) return found;
  }
  return null;
}

function readCachedResult(currentVersion: string): UpdateCheckResult | null {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as UpdateCheckResult;
    if (parsed.currentVersion !== currentVersion) return null;
    if (Date.now() - parsed.checkedAt > CACHE_TTL_MS) return null;
    return parsed;
  } catch {
    return null;
  }
}

function writeCachedResult(result: UpdateCheckResult): void {
  try {
    localStorage.setItem(CACHE_KEY, JSON.stringify(result));
  } catch {
    /* ignore storage errors */
  }
}

export function extractSha256(digest?: string | null): string | null {
  if (!digest) return null;
  const match = digest.trim().match(/^sha256:([a-f0-9]{64})$/i);
  return match ? match[1].toLowerCase() : null;
}

export function verifyCommandForOs(os: string, fileName: string): string {
  const safeName = fileName.replace(/["`$\\]/g, "");
  if (os === "linux") return `sha256sum "${safeName}"`;
  if (os === "macos") return `shasum -a 256 "${safeName}"`;
  if (os === "windows") return `Get-FileHash "${safeName}" -Algorithm SHA256`;
  return "";
}

export async function checkForUpdates(
  currentVersion: string,
  os: string,
  force = false,
): Promise<UpdateCheckResult> {
  if (!force) {
    const cached = readCachedResult(currentVersion);
    if (cached) return cached;
  }

  try {
    const res = await fetch(REPO_RELEASES_URL, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!res.ok) {
      throw new Error(`HTTP ${res.status}`);
    }
    const releases = (await res.json()) as GitHubRelease[];
    const candidates = releases
      .filter((r) => !r.draft && parseSemver(r.tag_name) !== null)
      .sort((a, b) => compareVersions(b.tag_name, a.tag_name));

    const newest = candidates[0];
    const hasNewer = newest && compareVersions(newest.tag_name, currentVersion) > 0;
    const matchedAsset = hasNewer ? pickAssetForOs(newest.assets, os) : null;
    const checksumsAsset = hasNewer
      ? newest.assets?.find((a) => /^SHA256SUMS\.txt$/i.test(a.name)) ?? null
      : null;
    const update: UpdateInfo | null = hasNewer
      ? {
          tag: newest.tag_name,
          version: newest.tag_name.replace(/^v/i, ""),
          name: newest.name || newest.tag_name,
          url: newest.html_url,
          publishedAt: newest.published_at || "",
          prerelease: newest.prerelease,
          notes: (newest.body || "").split("\n").slice(0, 4).join(" ").trim(),
          asset: matchedAsset,
          sha256: extractSha256(matchedAsset?.digest),
          checksumsUrl: checksumsAsset?.browser_download_url ?? null,
        }
      : null;

    const result: UpdateCheckResult = {
      checkedAt: Date.now(),
      currentVersion,
      update,
    };
    writeCachedResult(result);
    return result;
  } catch (err) {
    return {
      checkedAt: Date.now(),
      currentVersion,
      update: null,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

export async function openExternalUrl(url: string): Promise<void> {
  if (isTauri()) {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
      return;
    } catch {
      /* fallback below */
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
