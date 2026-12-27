import { useState } from "react";
import type { OperationSummary } from "../types";
import { formatDuration } from "../format";

// benchmarks/compare_zip.py, Linux x64, FluxZip 0.2.1, p7zip 16.02, Info-ZIP 3.0/6.0.
// These timings are independent of the current archive. Never extrapolate to its size.
const reference = [
  ["FluxZip 0.2.1",103,60], ["p7zip 16.02",221,60], ["Info-ZIP",523,185]
] as const;

export function Comparison({ summary, sv, extract }: {
  summary: OperationSummary; sv: boolean; extract: boolean;
}) {
  const [tool, setTool] = useState("WinZip");
  const [time, setTime] = useState("");
  const ms = Number(time.replace(",", ".")) * 1000;
  const delta = ms - summary.elapsed_ms;
  const column = extract ? 2 : 1;
  const max = Math.max(...reference.map(r => r[column]));
  return <details className="comparison">
    <summary>{sv ? "Jämför tiden" : "Compare time"} · {formatDuration(summary.elapsed_ms)}</summary>
    <p>{sv ? "Ange tiden för samma filer, format och inställningar på samma enhet. Jämför endast själva arkiveringen." :
      "Enter the time for the same files, format and settings on this device. Compare archive processing only."}</p>
    <div className="compare-row">
      <select className="select-input" aria-label={sv ? "Program" : "App"} value={tool} onChange={e => {setTool(e.target.value); setTime("");}}>
        {["WinZip","p7zip","7-Zip","WinRAR","ZArchiver","RAR","Info-ZIP"].map(t => <option key={t}>{t}</option>)}
      </select>
      <input className="text-input" inputMode="decimal" aria-label={sv ? "Sekunder" : "Seconds"} value={time}
        placeholder={sv ? "Sekunder" : "Seconds"} onChange={e => setTime(e.target.value)} />
    </div>
    {Number.isFinite(ms) && ms > 0 && <output aria-live="polite">
      {delta === 0 ? (sv ? "Samma tid" : "Same time") :
        (delta > 0 ? "FluxZip" : tool) + (sv ? " tog " : " took ") + formatDuration(Math.round(Math.abs(delta))) +
        (sv ? " mindre tid." : " less time.")}
    </output>}
    {summary.format === "zip" && <section>
      <strong>{sv ? "Separat ZIP-test" : "Separate ZIP test"} · {extract ? (sv ? "Uppackning" : "Extraction") : (sv ? "Komprimering" : "Compression")}</strong>
      {reference.map(r => <div key={r[0]} className="ref-time">
        <span>{r[0]}</span><meter min={0} max={max} value={r[column]}/><span>{r[column]} ms</span>
      </div>)}
      <small>{sv ? "Linux x64, 32 MiB, 32 filer, nivå 6. Median av fem körningar med respektive programs ZIP-fil. Detta är ett referenstest, inte tider för dina filer." :
        "Linux x64, 32 MiB, 32 files, level 6. Median of five runs with each tool’s ZIP. These measurements are independent of your files."}</small>
    </section>}
  </details>;
}
