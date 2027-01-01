import type { InputSummary } from "../types";
import { archiveSuffix, validLeaf } from "../compressDraft";

export function menuSelection(row:InputSummary, selection:InputSummary[]) {
  return selection.some(item=>item.path===row.path) ? selection.map(item=>item.path) : [row.path];
}

export function quickTarget(row:InputSummary, extracting:boolean, entries:InputSummary[]) {
  const suffix = extracting ? archiveSuffix(row.name) : "";
  const stem = suffix ? row.name.slice(0,-suffix.length) : row.name;
  const base = extracting && (!validLeaf(stem) || stem.trim()!==stem) ? "Extracted" : stem;
  if (!validLeaf(row.name) || !row.path.endsWith(row.name) || !validLeaf(base)) return null;
  const prefix = row.path.slice(0,-row.name.length);
  if (!/[\\/]$/.test(prefix)) return null;
  const used = new Set(entries.map(file=>file.name.toLowerCase()));
  for (let i=0;i<=entries.length;i++) {
    const name=base+(i?" ("+i+")":"")+(extracting?"":".zip");
    if (!used.has(name.toLowerCase())) return prefix+name;
  }
  return null;
}
