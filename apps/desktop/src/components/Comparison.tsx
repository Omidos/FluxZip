import { android } from "../api";
// benchmarks/REFERENCE-0.4.0-cli.json and compare_zip_v04.py: same seeded VM dataset, ZIP L6.
// Real isolated tests, not estimates of this device or current files.
const reference = [["FluxZip 0.4.0",84.1,61.4],["7-Zip 26.06",205.6,37.3],["Info-ZIP",588.3,176.5]] as const;
export function ReferenceBenchmarks({sv}:{sv:boolean}) {
  return <details className="comparison reference-benchmarks">
    <summary>{sv?"Uppmätta referenstester":"Measured reference tests"}</summary>
    <p>{sv?"Detta är separata, reproducerbara mätningar. Resultaten gäller inte din telefon eller dina aktuella filer.":"These separate, reproducible measurements do not measure your phone or current files."}</p>
    {([false,true] as const).map(extract=>{const column=extract?2:1;const max=Math.max(...reference.map(r=>r[column]));return <section key={String(extract)}>
      <strong>{sv?(extract?"ZIP · Uppackning":"ZIP · Komprimering"):(extract?"ZIP · Extraction":"ZIP · Compression")}</strong>
      {reference.map(r=><div key={r[0]} className="ref-time"><span>{r[0]}</span>{android?<span className="ref-meter" role="meter" aria-label={r[0]} aria-valuemin={0} aria-valuemax={max} aria-valuenow={r[column]}><span style={{width:`${r[column]/max*100}%`}}/></span>:<meter min={0} max={max} value={r[column]}/>}<span>{r[column]} ms</span></div>)}
    </section>;})}
    <small>{sv?"Linux x64, AMD EPYC, 9 logiska kärnor, 32 filer / 32 MiB, ZIP nivå 6, median av 3 körningar. Underlag: benchmarks/REFERENCE-0.4.0-cli.json.":"Linux x64, AMD EPYC, 9 logical cores, 32 files / 32 MiB, ZIP level 6, median of 3 runs. Source: benchmarks/REFERENCE-0.4.0-cli.json."}</small>
  </details>;
}
