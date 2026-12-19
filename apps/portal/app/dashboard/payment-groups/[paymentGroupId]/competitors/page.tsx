"use client";

import { Alert, AutoComplete, Button, Card, Input, InputNumber, Space, Table, Tag, Tooltip, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import { CheckOutlined, CloseOutlined, DownloadOutlined, EditOutlined, UploadOutlined } from "@ant-design/icons";
import Paragraph from "antd/es/typography/Paragraph";
import * as XLSX from "xlsx";
import { useParams } from "next/navigation";
import { useCallback, useEffect, useRef, useState } from "react";
import { useCompetitorSearch } from "@/lib/hooks/use-competitor-search";
import { useT } from "@/lib/i18n-client";
import { centsToEuros, formatCents, optionalEurosToCents } from "@/lib/money";

type CompetitorRow = ReturnType<typeof useCompetitorSearch>["filteredRows"][number];

type Voucher = {
  id: string;
  note: string | null;
  createdAt: string;
  // empty = unused
  usedBy: { eventId: string; eventName: string | null; eventDate: string | null }[];
};

type PaymentGroupCompetitor = {
  eolCode: string;
  priceOverrideCents: number | null;
  firstName: string | null;
  lastName: string | null;
  club: string | null;
  vouchersLeft: number;
  vouchersUsed: number;
  vouchers: Voucher[];
};

type ToSettleRow = {
  eventId: string;
  eventName: string | null;
  eventDate: string | null;
  eolCode: string;
  firstName: string | null;
  lastName: string | null;
  problem: "noVoucher" | "unknownVoucher" | "sharedVoucher";
};

function competitorName(item: { firstName: string | null; lastName: string | null }) {
  return `${item.firstName ?? ""} ${item.lastName ?? ""}`.trim() || "Unknown";
}

export default function PaymentGroupCompetitorsPage() {
  const t = useT();
  const params = useParams<{ paymentGroupId: string }>();
  const paymentGroupId = params.paymentGroupId;
  const groupUrl = `/api/admin/payment-groups/${encodeURIComponent(paymentGroupId)}`;

  const [members, setMembers] = useState<PaymentGroupCompetitor[]>([]);
  const [toSettle, setToSettle] = useState<ToSettleRow[]>([]);
  const [groupName, setGroupName] = useState("");
  const [autoFromRegistrations, setAutoFromRegistrations] = useState(false);
  const [usesVouchers, setUsesVouchers] = useState(false);
  const [autoCount, setAutoCount] = useState(0);
  const [loading, setLoading] = useState(true);
  const [apiMessage, contextHolder] = message.useMessage();

  const loadMembers = useCallback(async () => {
    setLoading(true);
    const response = await fetch(groupUrl, { cache: "no-store" });
    if (!response.ok) {
      apiMessage.error(t("paymentGroups.saveError"));
      setLoading(false);
      return;
    }
    const payload = (await response.json()) as {
      paymentGroup: {
        name: string;
        autoFromRegistrations: boolean;
        usesVouchers: boolean;
        competitorsCount: number;
        competitors: PaymentGroupCompetitor[];
        toSettle: ToSettleRow[];
      };
    };
    setMembers(payload.paymentGroup.competitors);
    setToSettle(payload.paymentGroup.toSettle);
    setGroupName(payload.paymentGroup.name);
    setAutoFromRegistrations(payload.paymentGroup.autoFromRegistrations);
    setUsesVouchers(payload.paymentGroup.usesVouchers);
    setAutoCount(payload.paymentGroup.competitorsCount);
    setLoading(false);
  }, [paymentGroupId]);

  useEffect(() => {
    loadMembers();
  }, [loadMembers]);

  const { filteredRows: filteredAvailableCompetitors, searchInput, setSearchInput } = useCompetitorSearch({
    excludedCompetitorIds: members.map((m) => m.eolCode),
  });

  // Every change is one request to the group's API, then the list is read again.
  async function change(path: string, method: string, body?: unknown, errorKey: "saveError" | "deleteError" = "saveError") {
    const response = await fetch(`${groupUrl}/competitors${path}`, {
      method,
      headers: body === undefined ? undefined : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!response.ok) {
      apiMessage.error(t(`paymentGroups.${errorKey}`));
      return false;
    }
    await loadMembers();
    return true;
  }

  const addCompetitor = (item: CompetitorRow) => change("", "POST", { eolCode: item.eolNumber });
  const removeCompetitor = (eolCode: string) => change(`/${encodeURIComponent(eolCode)}`, "DELETE", undefined, "deleteError");

  const [editingPriceId, setEditingPriceId] = useState<string | null>(null);
  // euros, as typed
  const [editingPriceValue, setEditingPriceValue] = useState<number | null>(null);

  function startEditPrice(row: PaymentGroupCompetitor) {
    setEditingPriceId(row.eolCode);
    setEditingPriceValue(row.priceOverrideCents === null ? null : centsToEuros(row.priceOverrideCents));
  }

  function cancelEditPrice() {
    setEditingPriceId(null);
    setEditingPriceValue(null);
  }

  async function savePrice(eolCode: string) {
    const priceOverrideCents = optionalEurosToCents(editingPriceValue);
    if (priceOverrideCents === "invalid") {
      apiMessage.error(t("paymentGroups.invalid"));
      return;
    }
    if (await change(`/${encodeURIComponent(eolCode)}`, "PATCH", { priceOverrideCents })) {
      cancelEditPrice();
    }
  }

  // Vouchers: the note goes on every voucher given from this page until it is cleared.
  const [voucherNote, setVoucherNote] = useState("");
  const [giveCounts, setGiveCounts] = useState<Record<string, number | null>>({});
  const vouchersPath = (eolCode: string) => `/${encodeURIComponent(eolCode)}/vouchers`;

  const giveVouchers = (eolCode: string, count: number) => change(vouchersPath(eolCode), "POST", { count, note: voucherNote });
  const removeVoucher = (eolCode: string) => change(vouchersPath(eolCode), "DELETE");
  const attachVoucher = (row: ToSettleRow) => change(vouchersPath(row.eolCode), "POST", { eventId: row.eventId });

  async function giveCounted(eolCode: string) {
    const count = giveCounts[eolCode];
    if (count && (await giveVouchers(eolCode, count))) {
      setGiveCounts((prev) => ({ ...prev, [eolCode]: null }));
    }
  }

  const importInputRef = useRef<HTMLInputElement>(null);

  async function handleImportFile(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;

    const formData = new FormData();
    formData.append("file", file);
    formData.append("note", voucherNote);

    try {
      const response = await fetch(`${groupUrl}/import`, { method: "POST", body: formData });

      if (!response.ok) {
        const body = await response.json().catch(() => null);
        if (body?.error === "unknown_eol" && Array.isArray(body.notFound)) {
          apiMessage.error(t("paymentGroups.importUnknownEol").replace("{eolNumbers}", body.notFound.join(", ")));
        } else {
          apiMessage.error(t("paymentGroups.importError"));
        }
        return;
      }

      const body = await response.json();
      apiMessage.success(
        t(usesVouchers ? "paymentGroups.importSuccessVouchers" : "paymentGroups.importSuccess")
          .replace("{count}", String(body.imported))
          .replace("{vouchers}", String(body.vouchersGiven)),
      );
      await loadMembers();
    } catch {
      apiMessage.error(t("paymentGroups.importError"));
    }
  }

  function exportExcel() {
    const data = members.map((c) => ({
      [t("competitors.eolNumber")]: c.eolCode,
      [t("competitors.firstName")]: c.firstName ?? "",
      [t("competitors.lastName")]: c.lastName ?? "",
      ...(usesVouchers && {
        [t("paymentGroups.vouchersLeft")]: c.vouchersLeft,
        [t("paymentGroups.vouchersUsed")]: c.vouchersUsed,
      }),
    }));
    const ws = XLSX.utils.json_to_sheet(data);
    const wb = XLSX.utils.book_new();
    XLSX.utils.book_append_sheet(wb, ws, groupName.slice(0, 31) || "Members");
    XLSX.writeFile(wb, `${groupName || "payment-group"}.xlsx`);
  }

  const voucherColumns: ColumnsType<PaymentGroupCompetitor> = [
    { title: t("paymentGroups.vouchersLeft"), dataIndex: "vouchersLeft", key: "vouchersLeft", width: 110 },
    { title: t("paymentGroups.vouchersUsed"), dataIndex: "vouchersUsed", key: "vouchersUsed", width: 110 },
    {
      title: t("paymentGroups.vouchers"),
      key: "vouchers",
      width: 250,
      render: (_, row) => (
        <Space size={4}>
          <Space.Compact size="small">
            <InputNumber
              value={giveCounts[row.eolCode] ?? null}
              min={1}
              max={100}
              precision={0}
              style={{ width: 64 }}
              placeholder="N"
              onChange={(v) => setGiveCounts((prev) => ({ ...prev, [row.eolCode]: typeof v === "number" ? v : null }))}
              onPressEnter={() => giveCounted(row.eolCode)}
            />
            <Button size="small" disabled={!giveCounts[row.eolCode]} onClick={() => giveCounted(row.eolCode)}>
              {t("paymentGroups.giveVouchers")}
            </Button>
          </Space.Compact>
          <Button size="small" onClick={() => giveVouchers(row.eolCode, 1)}>+1</Button>
          <Tooltip title={t("paymentGroups.removeVoucher")}>
            <Button size="small" disabled={row.vouchersLeft === 0} onClick={() => removeVoucher(row.eolCode)}>
              −1
            </Button>
          </Tooltip>
        </Space>
      ),
    },
  ];

  const memberColumns: ColumnsType<PaymentGroupCompetitor> = [
    { title: t("competitors.eolNumber"), dataIndex: "eolCode", key: "eolCode", width: 120 },
    {
      title: t("competitors.fullName"),
      key: "name",
      width: 200,
      defaultSortOrder: "ascend",
      sorter: (a, b) =>
        (a.lastName ?? "").localeCompare(b.lastName ?? "") || (a.firstName ?? "").localeCompare(b.firstName ?? ""),
      render: (_, row) => competitorName({ firstName: row.firstName, lastName: row.lastName }),
    },
    { title: t("competitors.club"), dataIndex: "club", key: "club", width: 180 },
    ...(usesVouchers ? voucherColumns : []),
    {
      title: t("paymentGroups.competitorPriceOverride"),
      key: "priceOverrideCents",
      width: 230,
      render: (_, row) =>
        editingPriceId === row.eolCode ? (
          <Space.Compact size="small">
            <Input style={{ width: 28, pointerEvents: "none", textAlign: "center" }} value="€" readOnly tabIndex={-1} />
            <InputNumber
              autoFocus
              value={editingPriceValue}
              min={0}
              precision={2}
              style={{ width: 100 }}
              onChange={(v) => setEditingPriceValue(typeof v === "number" ? v : null)}
              placeholder="-"
              onPressEnter={() => savePrice(row.eolCode)}
            />
            <Button size="small" icon={<CheckOutlined />} onClick={() => savePrice(row.eolCode)} />
            <Button size="small" icon={<CloseOutlined />} onClick={cancelEditPrice} />
          </Space.Compact>
        ) : (
          <Space size={4}>
            <span>{formatCents(row.priceOverrideCents)}</span>
            <Button type="text" size="small" icon={<EditOutlined />} onClick={() => startEditPrice(row)} />
          </Space>
        ),
    },
    {
      title: t("paymentGroups.actions"),
      key: "actions",
      width: 100,
      render: (_, row) => (
        <Button size="small" danger onClick={() => removeCompetitor(row.eolCode)}>
          {t("paymentGroups.removeCompetitor")}
        </Button>
      ),
    },
  ];

  const top5 = filteredAvailableCompetitors.slice(0, 5);

  const autocompleteOptions = searchInput.trim()
    ? top5.map((row) => ({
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

  function handleSelect(_: string, option: (typeof autocompleteOptions)[number]) {
    addCompetitor(option.row);
    setSearchInput("");
  }

  if (!loading && autoFromRegistrations) {
    return (
      <>
        {contextHolder}
        <Alert
          type="info"
          showIcon
          message={t("paymentGroups.autoMembersTitle")}
          description={t("paymentGroups.autoMembersDescription").replace("{count}", String(autoCount))}
        />
      </>
    );
  }

  return (
    <>
      {contextHolder}
      <input ref={importInputRef} type="file" accept=".csv,.txt" style={{ display: "none" }} onChange={handleImportFile} />

      <AutoComplete
        value={searchInput}
        options={autocompleteOptions}
        onSearch={setSearchInput}
        onSelect={handleSelect}
        placeholder={t("paymentGroups.searchCompetitors")}
        style={{ width: "100%" }}
      />

      <Card
        size="small"
        title={`${t("paymentGroups.selectedCompetitors")} (${members.length})`}
        extra={
          <Space>
            {usesVouchers && (
              <Input
                value={voucherNote}
                onChange={(event) => setVoucherNote(event.target.value)}
                placeholder={t("paymentGroups.voucherNote")}
                maxLength={200}
                allowClear
                style={{ width: 260 }}
              />
            )}
            <Tooltip title={t(usesVouchers ? "paymentGroups.importHintVouchers" : "paymentGroups.importHint")}>
              <Button icon={<UploadOutlined />} onClick={() => importInputRef.current?.click()}>
                {t("paymentGroups.importCsv")}
              </Button>
            </Tooltip>
            <Button icon={<DownloadOutlined />} disabled={members.length === 0} onClick={exportExcel}>
              {t("paymentGroups.exportExcel")}
            </Button>
          </Space>
        }
      >
        <Table
          loading={loading}
          rowKey={(row) => row.eolCode}
          dataSource={members}
          pagination={{ pageSize: 25 }}
          columns={memberColumns}
          locale={{ emptyText: t("competitors.empty") }}
          scroll={{ x: usesVouchers ? 1300 : 830 }}
          expandable={
            usesVouchers
              ? {
                  rowExpandable: (row) => row.vouchers.length > 0,
                  expandedRowRender: (row) => (
                    <Table
                      size="small"
                      rowKey={(voucher) => voucher.id}
                      dataSource={row.vouchers}
                      pagination={false}
                      columns={[
                        {
                          title: t("paymentGroups.voucherGiven"),
                          dataIndex: "createdAt",
                          width: 140,
                          render: (value: string) => new Date(value).toLocaleDateString(),
                        },
                        { title: t("paymentGroups.voucherNoteColumn"), dataIndex: "note", render: (value: string | null) => value ?? "-" },
                        {
                          title: t("paymentGroups.voucherUsedAt"),
                          key: "usedBy",
                          render: (_, voucher) =>
                            voucher.usedBy.length === 0
                              ? t("paymentGroups.voucherUnused")
                              : voucher.usedBy
                                  .map((event) => `${event.eventName ?? t("paymentGroups.unknownEvent")} (${event.eventDate ?? "-"})`)
                                  .join(", "),
                        },
                      ]}
                    />
                  ),
                }
              : undefined
          }
          onRow={(row) => ({
            // Gray out competitors who have no voucher left: the group does not cover them until they get more.
            style: usesVouchers && row.vouchersLeft === 0 ? { opacity: 0.45 } : undefined,
          })}
        />
      </Card>

      {usesVouchers && (
        <Card size="small" title={`${t("paymentGroups.toSettleTitle")} (${toSettle.length})`} style={{ marginTop: 16 }}>
          <Paragraph style={{ color: "#595959" }}>{t("paymentGroups.toSettleHint")}</Paragraph>
          <Table
            loading={loading}
            rowKey={(row) => `${row.eventId}|${row.eolCode}`}
            dataSource={toSettle}
            pagination={{ pageSize: 25 }}
            locale={{ emptyText: t("paymentGroups.toSettleEmpty") }}
            scroll={{ x: 830 }}
            columns={[
              { title: t("competitors.eolNumber"), dataIndex: "eolCode", key: "eolCode", width: 120 },
              { title: t("competitors.fullName"), key: "name", width: 200, render: (_, row) => competitorName(row) },
              {
                title: t("paymentGroups.toSettleEvent"),
                dataIndex: "eventName",
                key: "eventName",
                render: (value: string | null) => value ?? t("paymentGroups.unknownEvent"),
              },
              {
                title: t("paymentGroups.toSettleDate"),
                dataIndex: "eventDate",
                key: "eventDate",
                width: 120,
                render: (value: string | null) => value ?? "-",
              },
              {
                title: t("paymentGroups.toSettleProblem"),
                dataIndex: "problem",
                key: "problem",
                render: (value: ToSettleRow["problem"]) => (
                  <Tag color={value === "noVoucher" ? "gold" : "red"}>{t(`paymentGroups.problem.${value}`)}</Tag>
                ),
              },
              {
                title: t("paymentGroups.actions"),
                key: "actions",
                width: 220,
                render: (_, row) => (
                  <Button size="small" onClick={() => attachVoucher(row)}>
                    {t("paymentGroups.attachVoucher")}
                  </Button>
                ),
              },
            ]}
          />
        </Card>
      )}
    </>
  );
}
