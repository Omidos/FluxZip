export type ArchiveFormat =
  | "zip"
  | "seven_zip"
  | "tar"
  | "tar_gz"
  | "tar_xz"
  | "tar_bz2"
  | "tar_zst"
  | "gz"
  | "xz"
  | "bz2"
  | "zst"
  | "rar"
  | "iso"
  | "wim"
  | "cab"
  | "msi"
  | "unknown";

export type CompressionProfile = "fast_zip" | "smallest_7z" | "ultra_fast_zst";
export type OverwritePolicy = "error" | "overwrite" | "skip";
export type AppView = "start" | "compress" | "archive" | "operation";
export type Lang = "sv" | "en";
export type ThemeMode = "system" | "light" | "dark";

export interface HardwareInfo {
  cpuCores: number;
  arch: string;
  simdFeatures: string[];
  gpuName: string | null;
  cudaAvailable: boolean;
  nvcompAvailable: boolean;
  accelerationSummary: string;
}

export interface SystemInfo {
  version: string;
  cpuCores: number;
  hasSevenzip: boolean;
  sevenzipPath: string | null;
  os: string;
  downloadReviewAvailable?: boolean;
  webdavReviewAvailable?: boolean;
  hardware?: HardwareInfo;
}

export interface HardwareUsage {
  cpuTotalPercent: number | null;
  corePercents: number[];
  gpuPercent: number | null;
  gpuSource: string | null;
  source: string;
}

export interface InputSummary {
  path: string;
  name: string;
  isDir: boolean;
  sizeBytes: number;
  fileCount: number;
  modified?: string | null;
  childCount?: number | null;
}

export interface ArchiveEntry {
  path: string;
  is_dir: boolean;
  uncompressed_size: number;
  compressed_size: number;
  modified: string | null;
  crc32: number | null;
  encrypted: boolean;
  method: string;
  has_block_index: boolean;
}

export interface ArchiveListing {
  path: string;
  format: ArchiveFormat;
  engine: string;
  encrypted: boolean;
  total_uncompressed: number;
  total_compressed: number;
  entries: ArchiveEntry[];
}

export interface ProgressEvent {
  phase: string;
  bytes_processed: number;
  total_bytes: number;
  compressed_bytes: number;
  files_processed: number;
  total_files: number;
  current_entry: string | null;
  speed_bytes_per_sec: number;
  eta_seconds: number | null;
  percent: number;
  engine: string;
  blocks_completed: number;
  blocks_total: number;
}

export interface OperationSummary {
  engine: string;
  format: ArchiveFormat;
  files_count: number;
  directories_count?: number | null;
  destination_dir?: string | null;
  input_bytes: number;
  output_bytes: number;
  elapsed_ms: number;
  speed_bytes_per_sec: number;
  ratio_percent: number;
  output_paths: string[];
}

export interface CompressRequest {
  inputs: string[];
  output: string;
  downloads?: boolean;
  destination?: string;
  format: ArchiveFormat;
  level: number;
  threads: number;
  blockSize: number;
  volumeSize: number | null;
  password: string | null;
  encryptHeaders: boolean;
  overwrite: OverwritePolicy;
  keepBoth?: boolean;
}

export interface ExtractRequest {
  archive: string;
  outputDir: string;
  include: string[];
  threads: number;
  password: string | null;
  overwrite: OverwritePolicy;
}
