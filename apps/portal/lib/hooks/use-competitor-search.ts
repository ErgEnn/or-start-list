"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import type { CompetitorSearchResult } from "@/lib/competitors";

export type CompetitorRow = {
  /** the EOL code, under both names */
  competitorId: string;
  eolNumber: string;
  firstName: string;
  lastName: string;
  /** gender and birth as they count: the open desk correction when there is one, else the register's */
  gender: "male" | "female" | null;
  /** a desk correction may be a year alone */
  dob: string | null;
  genderCorrected: boolean;
  dobCorrected: boolean;
  club: string | null;
  siCard: string | null;
  /** added at a desk, the register does not have them yet */
  provisional: boolean;
};

function toRow(row: CompetitorSearchResult["competitors"][number]): CompetitorRow {
  return {
    competitorId: row.eolCode,
    eolNumber: row.eolCode,
    firstName: row.firstName,
    lastName: row.lastName,
    gender: (row.correctedGender as CompetitorRow["gender"]) ?? row.gender,
    dob: row.correctedBirth ?? row.birthDate,
    genderCorrected: row.correctedGender !== null,
    dobCorrected: row.correctedBirth !== null,
    club: row.club || null,
    siCard: row.siCards.join(", ") || null,
    provisional: row.provisional,
  };
}

type UseCompetitorSearchOptions = {
  excludedCompetitorIds?: string[];
  /** the page of matches to load, by name */
  limit?: number;
  offset?: number;
};

/** Searches the competitor directory on the server as the user types. */
export function useCompetitorSearch(options?: UseCompetitorSearchOptions) {
  const excludedCompetitorIds = options?.excludedCompetitorIds ?? [];
  const limit = options?.limit ?? 200;
  const offset = options?.offset ?? 0;
  const [rows, setRows] = useState<CompetitorRow[]>([]);
  const [total, setTotal] = useState(0);
  const [searchInput, setSearchInput] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [loading, setLoading] = useState(true);
  const [reloads, setReloads] = useState(0);

  useEffect(() => {
    const timeout = setTimeout(() => setSearchQuery(searchInput.trim()), 250);
    return () => clearTimeout(timeout);
  }, [searchInput]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    const query = new URLSearchParams({ q: searchQuery, limit: String(limit), offset: String(offset) });
    fetch(`/api/admin/competitors?${query}`, { cache: "no-store", signal: controller.signal })
      .then(async (response) => {
        if (!response.ok) {
          throw new Error(`Failed to load competitors (${response.status})`);
        }
        const payload = (await response.json()) as CompetitorSearchResult;
        setRows(payload.competitors.map(toRow));
        setTotal(payload.total);
        setLoading(false);
      })
      .catch((error) => {
        // an aborted request was replaced by a newer one
        if (!controller.signal.aborted) {
          console.error(error);
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [searchQuery, limit, offset, reloads]);

  const refresh = useCallback(() => setReloads((count) => count + 1), []);

  const filteredRows = useMemo(() => {
    const excluded = new Set(excludedCompetitorIds);
    return excluded.size > 0 ? rows.filter((row) => !excluded.has(row.competitorId)) : rows;
  }, [rows, excludedCompetitorIds]);

  return {
    filteredRows,
    /** all matches on the server, of which `filteredRows` is one page */
    total,
    searchInput,
    setSearchInput,
    loading,
    refresh,
  };
}
