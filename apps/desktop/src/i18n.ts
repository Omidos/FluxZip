import type { Lang } from "./types";

export interface Messages {
  appTagline: string;
  navStart: string;
  navCompress: string;
  navArchive: string;
  demoBadge: string;
  themeLabel: string;
  themeSystem: string;
  themeLight: string;
  themeDark: string;
  langToggleLabel: string;

  // Start view
  dropTitle: string;
  dropSubtitle: string;
  dropActive: string;
  createArchive: string;
  openArchive: string;
  engineReady: string;
  engineMissing: string;
  coresLabel: string;
  formatSupportNote: string;
  perUserNote: string;
  linuxNote: string;
  recentPreview: string;

  // Compress view
  compressHeading: string;
  compressSub: string;
  profileFastZipTitle: string;
  profileFastZipDesc: string;
  profileFastZipBadge: string;
  profileSmallestTitle: string;
  profileSmallestDesc: string;
  profileSmallestBadge: string;
  profileZstTitle: string;
  profileZstDesc: string;
  profileZstBadge: string;
  inputsHeading: string;
  addFiles: string;
  addFolder: string;
  clearList: string;
  noInputsYet: string;
  outputLabel: string;
  browse: string;
  advancedTitle: string;
  levelLabel: string;
  levelStore: string;
  levelFast: string;
  levelBalanced: string;
  levelSmallest: string;
  threadsLabel: string;
  threadsAuto: string;
  blockSizeLabel: string;
  volumeSizeLabel: string;
  volumeNone: string;
  passwordLabel: string;
  passwordPlaceholder: string;
  encryptHeadersLabel: string;
  overwriteLabel: string;
  overwriteError: string;
  overwriteSkip: string;
  overwriteReplace: string;
  startCompressBtn: string;
  backBtn: string;

  // Archive view
  archiveHeading: string;
  searchPlaceholder: string;
  entriesCount: string;
  encryptedBadge: string;
  blockIndexedBadge: string;
  testIntegrity: string;
  extractSelected: string;
  extractAll: string;
  colName: string;
  colSize: string;
  colPacked: string;
  colRatio: string;
  colMethod: string;
  emptyFilter: string;
  integrityOk: string;
  passwordPromptTitle: string;
  passwordPromptDesc: string;
  confirmBtn: string;

  // Operation view
  opCompressing: string;
  opExtracting: string;
  opTesting: string;
  opDone: string;
  opCancelled: string;
  opError: string;
  speedLabel: string;
  etaLabel: string;
  blocksLabel: string;
  elapsedLabel: string;
  sizeResultLabel: string;
  ratioLabel: string;
  engineLabel: string;
  cancelBtn: string;
  doneBackBtn: string;
  openArchiveResult: string;
  calculating: string;
  blocksLegendPending: string;
  blocksLegendActive: string;
  blocksLegendDone: string;
}

const sv: Messages = {
  appTagline: "Parallell arkivering",
  navStart: "Start",
  navCompress: "Komprimera",
  navArchive: "Arkiv",
  demoBadge: "Förhandsvisning",
  themeLabel: "Byt tema",
  themeSystem: "System",
  themeLight: "Ljust",
  themeDark: "Mörkt",
  langToggleLabel: "Switch to English",

  dropTitle: "Släpp filer, mappar eller arkiv här",
  dropSubtitle: "Filer komprimeras parallellt på alla kärnor. Arkiv öppnas direkt.",
  dropActive: "Släpp för att starta",
  createArchive: "Skapa arkiv",
  openArchive: "Öppna arkiv",
  engineReady: "7-Zip-motor redo",
  engineMissing: "7-Zip saknas (ZIP & Zstd aktiva)",
  coresLabel: "kärnor",
  formatSupportNote: "Skapar ZIP/Zip64, 7z, TAR.ZST, TAR.XZ, TAR.GZ · Öppnar även RAR, ISO, WIM, CAB",
  perUserNote: "Användarinstallation på Windows (kräver inga adminrättigheter)",
  linuxNote: "Linux (x86_64 · skrivbordsapp)",
  recentPreview: "Förhandsvisa gränssnitt",

  compressHeading: "Skapa nytt arkiv",
  compressSub: "Välj en profil — FluxFiles väljer automatiskt snabbaste motor.",
  profileFastZipTitle: "Snabb & kompatibel",
  profileFastZipDesc: "Parallell ZIP / Zip64 i ren Rust. Öppnas överallt.",
  profileFastZipBadge: "ZIP",
  profileSmallestTitle: "Minsta filstorlek",
  profileSmallestDesc: "Flertrådad 7z LZMA2 via 7-Zip. Bäst komprimering.",
  profileSmallestBadge: "7z",
  profileZstTitle: "Ultrasnabb backup",
  profileZstDesc: "Flertrådad TAR.ZST i ren Rust för lokala backuper.",
  profileZstBadge: "TAR.ZST",
  inputsHeading: "Valda filer och mappar",
  addFiles: "Lägg till filer",
  addFolder: "Lägg till mapp",
  clearList: "Rensa",
  noInputsYet: "Inga filer tillagda ännu. Lägg till filer eller mappar för att börja.",
  outputLabel: "Spara som",
  browse: "Bläddra",
  advancedTitle: "Avancerade inställningar",
  levelLabel: "Komprimeringsnivå",
  levelStore: "Lagra",
  levelFast: "Snabb",
  levelBalanced: "Balanserad",
  levelSmallest: "Minst",
  threadsLabel: "Trådar",
  threadsAuto: "Auto (alla kärnor)",
  blockSizeLabel: "Blockstorlek (ZIP)",
  volumeSizeLabel: "Dela i volymer",
  volumeNone: "En fil",
  passwordLabel: "Lösenord (AES-256)",
  passwordPlaceholder: "Valfritt — lämnas tomt utan kryptering",
  encryptHeadersLabel: "Kryptera även filnamn (.7z)",
  overwriteLabel: "Om filen redan finns",
  overwriteError: "Fråga / stoppa",
  overwriteSkip: "Hoppa över",
  overwriteReplace: "Skriv över",
  startCompressBtn: "Komprimera nu",
  backBtn: "Tillbaka",

  archiveHeading: "Arkivinnehåll",
  searchPlaceholder: "Filtrera filer...",
  entriesCount: "poster",
  encryptedBadge: "Krypterad",
  blockIndexedBadge: "Block-index",
  testIntegrity: "Kontrollera",
  extractSelected: "Packa upp markerade",
  extractAll: "Packa upp allt",
  colName: "Namn",
  colSize: "Storlek",
  colPacked: "Packad",
  colRatio: "Grad",
  colMethod: "Metod",
  emptyFilter: "Inga filer matchar din sökning.",
  integrityOk: "Arkivet verifierades utan fel.",
  passwordPromptTitle: "Lösenord krävs",
  passwordPromptDesc: "Detta arkiv är krypterat. Ange lösenord för att öppna det.",
  confirmBtn: "Öppna",

  opCompressing: "Komprimerar arkiv…",
  opExtracting: "Packar upp arkiv…",
  opTesting: "Kontrollerar integritet…",
  opDone: "Klart!",
  opCancelled: "Avbrutet",
  opError: "Ett fel uppstod",
  speedLabel: "Hastighet",
  etaLabel: "Tid kvar",
  blocksLabel: "Block",
  elapsedLabel: "Förfluten tid",
  sizeResultLabel: "Storlek",
  ratioLabel: "Kvot",
  engineLabel: "Motor",
  cancelBtn: "Avbryt",
  doneBackBtn: "Tillbaka till start",
  openArchiveResult: "Visa arkiv",
  calculating: "Beräknar…",
  blocksLegendPending: "Väntar",
  blocksLegendActive: "Aktiv",
  blocksLegendDone: "Klar",
};

const en: Messages = {
  appTagline: "Parallel archiving",
  navStart: "Start",
  navCompress: "Compress",
  navArchive: "Archive",
  demoBadge: "Preview mode",
  themeLabel: "Toggle theme",
  themeSystem: "System",
  themeLight: "Light",
  themeDark: "Dark",
  langToggleLabel: "Byt till svenska",

  dropTitle: "Drop files, folders, or archives here",
  dropSubtitle: "Files compress in parallel on every core. Archives open immediately.",
  dropActive: "Drop to begin",
  createArchive: "Create archive",
  openArchive: "Open archive",
  engineReady: "7-Zip engine ready",
  engineMissing: "7-Zip missing (ZIP & Zstd active)",
  coresLabel: "cores",
  formatSupportNote: "Creates ZIP/Zip64, 7z, TAR.ZST, TAR.XZ, TAR.GZ · Also opens RAR, ISO, WIM, CAB",
  perUserNote: "Per-user Windows install (no administrator rights required)",
  linuxNote: "Linux (x86_64 · desktop app)",
  recentPreview: "Preview screens",

  compressHeading: "Create new archive",
  compressSub: "Pick a profile — FluxFiles automatically selects the fastest engine.",
  profileFastZipTitle: "Fast & compatible",
  profileFastZipDesc: "Parallel ZIP / Zip64 in native Rust. Opens everywhere.",
  profileFastZipBadge: "ZIP",
  profileSmallestTitle: "Smallest size",
  profileSmallestDesc: "Multi-threaded 7z LZMA2 via 7-Zip. Maximum compression.",
  profileSmallestBadge: "7z",
  profileZstTitle: "Ultra-fast backup",
  profileZstDesc: "Multi-threaded TAR.ZST in native Rust for local backups.",
  profileZstBadge: "TAR.ZST",
  inputsHeading: "Selected files and folders",
  addFiles: "Add files",
  addFolder: "Add folder",
  clearList: "Clear",
  noInputsYet: "No files added yet. Add files or folders to get started.",
  outputLabel: "Save as",
  browse: "Browse",
  advancedTitle: "Advanced settings",
  levelLabel: "Compression level",
  levelStore: "Store",
  levelFast: "Fast",
  levelBalanced: "Balanced",
  levelSmallest: "Smallest",
  threadsLabel: "Threads",
  threadsAuto: "Auto (all cores)",
  blockSizeLabel: "Block size (ZIP)",
  volumeSizeLabel: "Split volumes",
  volumeNone: "Single file",
  passwordLabel: "Password (AES-256)",
  passwordPlaceholder: "Optional — leave blank for no encryption",
  encryptHeadersLabel: "Encrypt filenames too (.7z)",
  overwriteLabel: "If destination exists",
  overwriteError: "Ask / stop",
  overwriteSkip: "Skip existing",
  overwriteReplace: "Overwrite",
  startCompressBtn: "Compress now",
  backBtn: "Back",

  archiveHeading: "Archive contents",
  searchPlaceholder: "Filter files...",
  entriesCount: "entries",
  encryptedBadge: "Encrypted",
  blockIndexedBadge: "Block-indexed",
  testIntegrity: "Test integrity",
  extractSelected: "Extract selected",
  extractAll: "Extract all",
  colName: "Name",
  colSize: "Size",
  colPacked: "Packed",
  colRatio: "Ratio",
  colMethod: "Method",
  emptyFilter: "No entries match your filter.",
  integrityOk: "Archive verified with no errors.",
  passwordPromptTitle: "Password required",
  passwordPromptDesc: "This archive is encrypted. Enter its password to open it.",
  confirmBtn: "Open",

  opCompressing: "Compressing archive…",
  opExtracting: "Extracting archive…",
  opTesting: "Verifying integrity…",
  opDone: "Done!",
  opCancelled: "Cancelled",
  opError: "An error occurred",
  speedLabel: "Speed",
  etaLabel: "Time left",
  blocksLabel: "Blocks",
  elapsedLabel: "Elapsed",
  sizeResultLabel: "Size",
  ratioLabel: "Ratio",
  engineLabel: "Engine",
  cancelBtn: "Cancel",
  doneBackBtn: "Back to start",
  openArchiveResult: "View archive",
  calculating: "Calculating…",
  blocksLegendPending: "Pending",
  blocksLegendActive: "Active",
  blocksLegendDone: "Done",
};

export function getMessages(lang: Lang): Messages {
  return lang === "sv" ? sv : en;
}
