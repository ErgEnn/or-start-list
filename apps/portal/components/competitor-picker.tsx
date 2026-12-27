"use client";

import { AutoComplete, Space } from "antd";
import { type CompetitorRow, useCompetitorSearch } from "@/lib/hooks/use-competitor-search";

/** A search box over the competitors not yet in a list: picking one adds it. */
export function CompetitorPicker(props: {
  excludedCompetitorIds: string[];
  placeholder: string;
  onPick: (row: CompetitorRow) => void;
}) {
  const { filteredRows, searchInput, setSearchInput } = useCompetitorSearch({
    excludedCompetitorIds: props.excludedCompetitorIds,
  });
  const options = searchInput.trim()
    ? filteredRows.slice(0, 5).map((row) => ({
        value: row.competitorId,
        label: (
          <Space style={{ width: "100%", justifyContent: "space-between" }}>
            <span>
              <strong>{row.firstName} {row.lastName}</strong>
              {row.club ? ` — ${row.club}` : ""}
            </span>
            <span style={{ color: "#8c8c8c" }}>{row.eolNumber}</span>
          </Space>
        ),
        row,
      }))
    : [];
  return (
    <AutoComplete
      value={searchInput}
      options={options}
      onSearch={setSearchInput}
      onSelect={(_, option) => {
        props.onPick(option.row);
        setSearchInput("");
      }}
      placeholder={props.placeholder}
      style={{ width: "100%" }}
    />
  );
}
