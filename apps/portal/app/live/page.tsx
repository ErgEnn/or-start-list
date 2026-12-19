"use client";

import { useCallback, useEffect, useState } from "react";
import { en, type Translations } from "@/lib/i18n";
import { et, STORAGE_KEY } from "@/lib/i18n-client";

type LiveData = {
  count: number;
  eventName: string | null;
  lastUploadAt: string | null;
};

const AMBER = "#f59e0b";
const LATE_UPLOAD_MS = 5 * 60_000;

const time = (value: Date) => value.toLocaleTimeString("et-EE");

export default function LivePage() {
  // null until the first answer: a count that was never read is not 0
  const [data, setData] = useState<LiveData | null>(null);
  const [lastRefresh, setLastRefresh] = useState<Date | null>(null);
  const [stale, setStale] = useState(false);
  // A public screen: Estonian, as it always was, unless English was chosen in this browser's dashboard.
  const [text, setText] = useState<Translations>(et);

  useEffect(() => {
    if (localStorage.getItem(STORAGE_KEY) === "en") {
      setText(en);
    }
  }, []);

  const fetchCount = useCallback(async () => {
    try {
      const res = await fetch("/api/live", { cache: "no-store" });
      if (!res.ok) {
        throw new Error(`live: ${res.status}`);
      }
      setData((await res.json()) as LiveData);
      setLastRefresh(new Date());
      setStale(false);
    } catch {
      // Keep showing the last known value, marked as stale.
      setStale(true);
    }
  }, []);

  useEffect(() => {
    void fetchCount();
    const interval = setInterval(() => void fetchCount(), 60_000);
    return () => clearInterval(interval);
  }, [fetchCount]);

  const lastUpload = data?.lastUploadAt ? new Date(data.lastUploadAt) : null;
  // without fresh data the upload time is old news too
  const uploadLate = stale || !lastUpload || Date.now() - lastUpload.getTime() > LATE_UPLOAD_MS;

  return (
    <main
      style={{
        minHeight: "100dvh",
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        justifyContent: "center",
        textAlign: "center",
        padding: "24px",
        gap: "8px",
        background: "#0f172a",
        color: "#f8fafc",
        overflow: "hidden",
      }}
    >
      <div
        style={{
          fontSize: "clamp(1rem, 5vw, 1.75rem)",
          fontWeight: 500,
          color: "#94a3b8",
          letterSpacing: "0.02em",
        }}
      >
        {data?.eventName ?? text["live.title"]}
      </div>
      <div
        style={{
          fontSize: "clamp(5rem, 30vw, 14rem)",
          fontWeight: 800,
          lineHeight: 1,
          fontVariantNumeric: "tabular-nums",
          color: stale ? "#64748b" : undefined,
        }}
      >
        {data ? data.count : "–"}
      </div>
      <div
        style={{
          position: "fixed",
          bottom: "16px",
          left: 0,
          right: 0,
          fontSize: "0.8rem",
          color: "#64748b",
        }}
      >
        {data && (
          <div style={{ color: uploadLate ? AMBER : undefined }}>
            {text["live.lastUpload"]}{" "}
            {/* an old upload may be from another day */}
            {lastUpload ? (uploadLate ? lastUpload.toLocaleString("et-EE") : time(lastUpload)) : "–"}
          </div>
        )}
        <div>
          {lastRefresh ? `${text["live.updated"]} ${time(lastRefresh)}` : text["live.loading"]}
          {stale && <span style={{ color: AMBER }}> · {text["live.stale"]}</span>}
        </div>
      </div>
    </main>
  );
}
