import type {
  ArchiveListing,
  CompressRequest,
  ExtractRequest,
  InputSummary,
  OperationSummary,
  ProgressEvent,
  SystemInfo,
} from "./types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

export const android = isTauri() && /Android/i.test(navigator.userAgent);

async function documents(kind: string) {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string[]>("pick_documents", { kind });
}

export async function getSystemInfo(): Promise<SystemInfo> {
  if (!isTauri()) {
    const cores = typeof navigator !== "undefined" ? navigator.hardwareConcurrency || 8 : 8;
    return {
      version: "0.5.1",
      cpuCores: cores,
      hasSevenzip: true,
      sevenzipPath: "/usr/bin/7z",
      os: /Windows/i.test(navigator.userAgent)?"windows":/Mac OS X|Macintosh/i.test(navigator.userAgent)?"macos":"linux",
      hardware: {
        cpuCores: cores,
        arch: "x86_64",
        simdFeatures: ["AVX2", "BMI2", "AES-NI", "PCLMULQDQ"],
        gpuName: null,
        cudaAvailable: false,
        nvcompAvailable: false,
        accelerationSummary: "AVX2 · BMI2 · AES-NI · PCLMULQDQ",
      },
    };
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<SystemInfo>("get_system_info");
}

export async function getHardwareUsage(): Promise<import("./types").HardwareUsage> {
  if (!isTauri()) {
    const cores = typeof navigator !== "undefined" ? navigator.hardwareConcurrency || 8 : 8;
    const now = Date.now() / 320;
    const corePercents = Array.from({ length: cores }, (_, i) =>
      Math.round(Math.min(98, Math.max(18, 62 + Math.sin(now + i * 0.9) * 26 + Math.cos(now * 0.7 + i) * 10))),
    );
    const cpuTotalPercent = Math.round(corePercents.reduce((a, b) => a + b, 0) / Math.max(1, corePercents.length));
    return {
      cpuTotalPercent,
      corePercents,
      gpuPercent: null,
      gpuSource: null,
      source: "preview",
    };
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<import("./types").HardwareUsage>("get_hardware_usage");
}

export async function inspectInputs(paths: string[]): Promise<InputSummary[]> {
  if (!isTauri()) {
    return paths.map((p, idx) => ({
      path: p,
      name: p.split(/[\\/]/).pop() || p,
      isDir: idx === 1,
      sizeBytes: idx === 0 ? 268_435_456 : 24_117_248,
      fileCount: idx === 0 ? 1 : 2000,
    }));
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<InputSummary[]>("inspect_inputs", { paths });
}

export async function pickFiles(multiple = true, filters?: { name: string; extensions: string[] }[]): Promise<string[]> {
  if (android) return documents(multiple ? "files" : "archive");
  if (!isTauri()) return [];
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ multiple, directory: false, filters });
  if (!selected) return [];
  return Array.isArray(selected) ? selected : [selected];
}

export async function pickFolder(): Promise<string | null> {
  if (android) return (await documents("folder"))[0] ?? null;
  if (!isTauri()) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ multiple: false, directory: true });
  return typeof selected === "string" ? selected : null;
}

export async function pickSavePath(defaultPath: string): Promise<string | null> {
  if (!isTauri()) return "/demo/"+defaultPath;
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { invoke } = await import("@tauri-apps/api/core");
  const { join, homeDir } = await import("@tauri-apps/api/path");
  const dir=await invoke<{path:string}>("browse_files",{path:"downloads"}).then(value=>value.path).catch(()=>homeDir());
  const path=await save({ defaultPath: await join(dir, defaultPath) });
  if(!path)return null;
  const extension=defaultPath.match(/(\.tar\.zst|\.zip|\.7z)$/i)?.[1];
  return extension&&!path.toLowerCase().endsWith(extension.toLowerCase())?path+extension:path;
}

export async function clearStagedInputs(): Promise<void> {
  if(!android)return;
  const {invoke}=await import("@tauri-apps/api/core");
  await invoke("clear_staged_inputs");
}

export async function chooseAndroidDestination(): Promise<string | null> {
  return (await documents("destination"))[0] ?? null;
}

export async function getStorageAccess(): Promise<boolean> {
  if (!android) return true;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<boolean>("get_storage_access");
}

export async function getAndroidPalette(): Promise<{light:Record<string,string>;dark:Record<string,string>}|null> {
  if(!android)return null;
  const {invoke}=await import("@tauri-apps/api/core");
  const palette=await invoke<{light?:Record<string,string>;dark?:Record<string,string>}>("get_android_palette");
  return palette.light&&palette.dark?{light:palette.light,dark:palette.dark}:null;
}

export async function requestStorageAccess(): Promise<void> {
  if (!android) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("request_storage_access");
}

export async function openDestination(path: string, isArchive: boolean): Promise<void> {
  if (!isTauri()) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("open_destination", {path, isArchive});
}

export async function listArchive(path: string, password?: string): Promise<ArchiveListing> {
  if (!isTauri()) {
    return DEMO_LISTING;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<ArchiveListing>("list_archive", { path, password: password || null });
}

export async function startCompress(
  request: CompressRequest,
  onProgress: (ev: ProgressEvent) => void,
): Promise<OperationSummary> {
  if (!isTauri()) {
    return runDemoOperation("compress", request.format, onProgress);
  }
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<ProgressEvent>("fluxzip:progress", (e) => onProgress(e.payload));
  try {
    return await invoke<OperationSummary>("start_compress", { request });
  } finally {
    unlisten();
  }
}

export async function startExtract(
  request: ExtractRequest,
  onProgress: (ev: ProgressEvent) => void,
): Promise<OperationSummary> {
  if (!isTauri()) {
    return runDemoOperation("extract", "zip", onProgress);
  }
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<ProgressEvent>("fluxzip:progress", (e) => onProgress(e.payload));
  try {
    return await invoke<OperationSummary>("start_extract", { request });
  } finally {
    unlisten();
  }
}

export async function testArchive(
  path: string,
  password: string | undefined,
  onProgress: (ev: ProgressEvent) => void,
): Promise<OperationSummary> {
  if (!isTauri()) {
    return runDemoOperation("test", "zip", onProgress);
  }
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<ProgressEvent>("fluxzip:progress", (e) => onProgress(e.payload));
  try {
    return await invoke<OperationSummary>("test_archive", { path, password: password || null });
  } finally {
    unlisten();
  }
}

export async function cancelOperation(): Promise<void> {
  if (!isTauri()) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("cancel_operation");
}

export const DEMO_INPUTS: InputSummary[] = [
  {
    path: "./demo/kundregister_2026.sqlite",
    name: "kundregister_2026.sqlite",
    isDir: false,
    sizeBytes: 268_435_456,
    fileCount: 1,
  },
  {
    path: "./demo/kvitton_2026",
    name: "kvitton_2026",
    isDir: true,
    sizeBytes: 24_812_544,
    fileCount: 1842,
  },
];

export const DEMO_LISTING: ArchiveListing = {
  path: "./demo/backup_2026.zip",
  format: "zip",
  engine: "fluxzip-zip",
  encrypted: true,
  total_uncompressed: 293_248_000,
  total_compressed: 49_852_160,
  entries: [
    {
      path: "kundregister_2026.sqlite",
      is_dir: false,
      uncompressed_size: 268_435_456,
      compressed_size: 44_302_336,
      modified: "2026-12-27T09:15:00Z",
      crc32: 0x4f92a1c3,
      encrypted: false,
      method: "Deflate",
      has_block_index: true,
    },
    {
      path: "rapporter/",
      is_dir: true,
      uncompressed_size: 0,
      compressed_size: 0,
      modified: "2026-12-27T08:40:00Z",
      crc32: null,
      encrypted: false,
      method: "Store",
      has_block_index: false,
    },
    {
      path: "rapporter/årsbokslut_2026.pdf",
      is_dir: false,
      uncompressed_size: 12_451_840,
      compressed_size: 3_112_960,
      modified: "2026-12-26T16:22:00Z",
      crc32: 0x89ab1234,
      encrypted: true,
      method: "Deflate + AES-256",
      has_block_index: false,
    },
    {
      path: "rapporter/månadsöversikt_dec.xlsx",
      is_dir: false,
      uncompressed_size: 4_816_896,
      compressed_size: 1_204_224,
      modified: "2026-12-26T14:05:00Z",
      crc32: 0x11cd5678,
      encrypted: false,
      method: "Deflate",
      has_block_index: true,
    },
    {
      path: "konfiguration/produktionsnycklar.json",
      is_dir: false,
      uncompressed_size: 18_432,
      compressed_size: 4_096,
      modified: "2026-12-25T11:30:00Z",
      crc32: null,
      encrypted: true,
      method: "Deflate + AES-256",
      has_block_index: false,
    },
    {
      path: "loggar/system_2026-12.log",
      is_dir: false,
      uncompressed_size: 7_525_376,
      compressed_size: 1_228_544,
      modified: "2026-12-27T09:50:00Z",
      crc32: 0xaa44bb55,
      encrypted: false,
      method: "Deflate",
      has_block_index: true,
    },
  ],
};

function runDemoOperation(
  phase: string,
  format: OperationSummary["format"],
  onProgress: (ev: ProgressEvent) => void,
): Promise<OperationSummary> {
  return new Promise((resolve) => {
    const total = 268_435_456;
    const totalBlocks = 256;
    let step = 0;
    const maxSteps = 24;
    const engine =
      format === "seven_zip"
        ? "7-zip"
        : format === "tar_zst"
          ? "fluxzip-zstd"
          : "fluxzip-zip";
    const timer = window.setInterval(() => {
      step += 1;
      const pct = Math.min(100, (step / maxSteps) * 100);
      const done = Math.round((pct / 100) * totalBlocks);
      onProgress({
        phase,
        bytes_processed: Math.round((pct / 100) * total),
        total_bytes: total,
        compressed_bytes: Math.round((pct / 100) * 44_302_336),
        files_processed: step < maxSteps ? 1 : 2,
        total_files: 2,
        current_entry: "kundregister_2026.sqlite",
        speed_bytes_per_sec: 412 * 1024 * 1024,
        eta_seconds: step < maxSteps ? ((maxSteps - step) * 0.14) : null,
        percent: pct,
        engine,
        blocks_completed: done,
        blocks_total: totalBlocks,
      });
      if (step >= maxSteps) {
        window.clearInterval(timer);
        resolve({
          engine,
          format,
          files_count: 1843,
          input_bytes: phase==="extract"?44_302_336:total,
          output_bytes: phase==="extract"?total:44_302_336,
          directories_count: 1,
          elapsed_ms: 1420,
          speed_bytes_per_sec: 189 * 1024 * 1024,
          ratio_percent: 16.5,
          output_paths: ["./demo/backup_2026.zip"],
        });
      }
    }, 120);
  });
}

export interface CompressDestinationCheck { exists:boolean; suggestedOutput:string; canReplace:boolean; checkable:boolean }
export async function checkCompressDestination(request: Pick<CompressRequest,"output"|"downloads"|"destination">):Promise<CompressDestinationCheck>{
  if(!isTauri())return {exists:false,suggestedOutput:request.output,canReplace:true,checkable:true};
  const {invoke}=await import("@tauri-apps/api/core");
  return invoke<CompressDestinationCheck>("check_compress_destination",{output:request.output,downloads:request.downloads??null,destination:request.destination??null});
}
export async function renameArchive(path:string,newName:string):Promise<string>{
  if(!isTauri())return path.replace(/[^/\\]*$/,newName);
  const {invoke}=await import("@tauri-apps/api/core");
  return invoke<string>("rename_archive",{path,newName});
}
export async function deleteArchive(path:string):Promise<void>{
  if(!isTauri())return;
  const {invoke}=await import("@tauri-apps/api/core");
  await invoke<void>("delete_archive",{path});
}
