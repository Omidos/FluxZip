import { useEffect, useState } from "react";
import { getHardwareUsage, isTauri } from "../api";
import type { HardwareInfo, HardwareUsage } from "../types";

interface HardwareMonitorProps {
  sv: boolean;
  active: boolean;
  cpuCores: number;
  hardware?: HardwareInfo;
  engine?: string;
}

export function HardwareMonitor({
  sv,
  active,
  cpuCores,
  hardware,
  engine,
}: HardwareMonitorProps) {
  const [usage, setUsage] = useState<HardwareUsage>({
    cpuTotalPercent: null,
    corePercents: [],
    gpuPercent: null,
    gpuSource: null,
    source: isTauri() ? "system" : "preview",
  });

  useEffect(() => {
    if (!active) return;
    let alive = true;
    const poll = async () => {
      try {
        const next = await getHardwareUsage();
        if (alive) setUsage(next);
      } catch {
        /* ignore transient sampling errors */
      }
    };
    void poll();
    const id = window.setInterval(() => {
      void poll();
    }, 450);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [active]);

  const count = usage.corePercents.length || Math.max(1, cpuCores);
  const cores = usage.corePercents.length
    ? usage.corePercents
    : Array.from({ length: count }, () => 0);
  const hasRealCoreData = usage.corePercents.length > 0;
  const gpuActive = usage.gpuPercent !== null;
  const isPreview = usage.source === "preview";

  const gpuStatusText = gpuActive
    ? `${Math.round(usage.gpuPercent ?? 0)}%`
    : hardware?.gpuName
      ? hardware.cudaAvailable && engine?.includes("cuda")
        ? sv ? "Aktiv" : "Active"
        : sv ? "Viloläge (CPU-motor)" : "Idle (CPU engine)"
      : sv ? "Ingen GPU-sensor" : "No GPU sensor";

  return (
    <section
      className={`hw-monitor ${active ? "is-active" : ""}`}
      aria-label={sv ? "CPU- och GPU-aktivitet" : "CPU and GPU activity"}
    >
      <div className="hw-head">
        <div className="hw-title-row">
          <span className={`hw-live-dot ${active ? "pulse" : ""}`} aria-hidden="true" />
          <span className="hw-title">
            {sv ? "Kärn- och GPU-aktivitet" : "Core & GPU activity"}
          </span>
          {isPreview && (
            <span className="hw-tag">
              {sv ? "Simulerad förhandsvisning" : "Simulated preview"}
            </span>
          )}
        </div>
        <div className="hw-summary mono">
          <span>
            CPU{" "}
            <strong>
              {usage.cpuTotalPercent !== null ? `${Math.round(usage.cpuTotalPercent)}%` : "—"}
            </strong>
          </span>
          <span className="hw-sep">·</span>
          <span>
            {count} {sv ? "kärnor" : "cores"}
          </span>
          {hardware?.simdFeatures?.length ? (
            <>
              <span className="hw-sep">·</span>
              <span className="hw-simd">{hardware.simdFeatures.slice(0, 3).join(" / ")}</span>
            </>
          ) : null}
        </div>
      </div>

      <div className="hw-core-grid" role="list">
        {cores.map((pct, i) => {
          const clamped = Math.max(0, Math.min(100, Math.round(pct)));
          const level =
            clamped >= 75 ? "high" : clamped >= 40 ? "mid" : clamped > 8 ? "low" : "idle";
          return (
            <div
              key={i}
              role="listitem"
              className={`hw-core-cell ${level}`}
              title={`CPU ${i}: ${hasRealCoreData ? `${clamped}%` : "—"}`}
            >
              <div className="hw-core-bar-wrap">
                <div
                  className="hw-core-bar"
                  style={{ height: `${hasRealCoreData ? Math.max(6, clamped) : 8}%` }}
                />
              </div>
              <span className="hw-core-label mono">C{i}</span>
              <span className="hw-core-val mono">
                {hasRealCoreData ? `${clamped}` : "–"}
              </span>
            </div>
          );
        })}
      </div>

      <div className="hw-gpu-row">
        <div className="hw-gpu-meta">
          <span className="hw-gpu-badge mono">GPU</span>
          <span className="hw-gpu-name">
            {hardware?.gpuName || (sv ? "Integrerad / ej upptäckt" : "Integrated / not detected")}
          </span>
        </div>
        <div className="hw-gpu-meter">
          <div className="hw-gpu-track">
            <div
              className={`hw-gpu-fill ${gpuActive ? "has-data" : "idle"}`}
              style={{ width: gpuActive ? `${Math.max(3, Math.min(100, Math.round(usage.gpuPercent ?? 0)))}%` : "0%" }}
            />
          </div>
          <span className="hw-gpu-val mono">{gpuStatusText}</span>
        </div>
      </div>
    </section>
  );
}
