import { useState } from "react";
import { android } from "../api";
import type { OperationSummary } from "../types";
import { formatDuration } from "../format";

// benchmarks/REFERENCE-0.4.0-cli.json and compare_zip_v04.py: same seeded VM dataset, ZIP L6.
// These timings are independent of the current archive. Never extrapolate to its size.
const reference = [
  ["FluxZip 0.4.0",84.1,61.4], ["7-Zip 26.06",205.6,37.3], ["Info-ZIP",588.3,176.5]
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
        {["WinZip","p7zip","7-Zip","WinRAR","PeaZip","ZArchiver","RAR","Info-ZIP"].map(t => <option key={t}>{t}</option>)}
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
        <span>{r[0]}</span>{android?<span className="ref-meter" role="meter" aria-label={r[0]} aria-valuemin={0} aria-valuemax={max} aria-valuenow={r[column]}><span style={{width:`${r[column]/max*100}%`}}/></span>:<meter min={0} max={max} value={r[column]}/>}<span>{r[column]} ms</span>
      </div>)}
      <small>{sv ? "Referenstest på Linux x64 (AMD EPYC, 9 logiska kärnor), 32 filer / 32 MiB, ZIP nivå 6. Median av 3 körningar. Underlag: benchmarks/REFERENCE-0.4.0-cli.json. Inte tider för dina filer." :
        "Reference Linux x64 (AMD EPYC, 9 logical cores), 32 files / 32 MiB, ZIP level 6. Median of 3 runs. Source: benchmarks/REFERENCE-0.4.0-cli.json. Not measurements for your files."}</small>
    </section>}
  </details>;
}
