"use client";

import { Badge, Button, Card, Checkbox, Space, Table, Tag, message } from "antd";
import Paragraph from "antd/es/typography/Paragraph";
import { useParams, useRouter } from "next/navigation";
import { useEffect, useMemo, useState } from "react";
import { DownloadOutlined } from "@ant-design/icons";
import * as XLSX from "xlsx";
import { useT } from "@/lib/i18n-client";
import { centsToEuros, formatCents } from "@/lib/money";
import { uniqueSheetNames } from "@/lib/sheet-names";
import { useSetEventName } from "../event-name-context";

type PaymentMethod = "cash" | "transfer" | "debt" | "other" | "stebby";

type RegistrationRow = {
  eolCode: string;
  firstName: string | null;
  lastName: string | null;
  courseId: string | null;
  courseName: string | null;
  priceCents: number;
  paidCents: number;
  paymentMethod: PaymentMethod;
  paymentGroupId: string | null;
  paymentGroupName: string | null;
  withoutVoucher: boolean;
  cancelled: boolean;
};

type Sum = { count: number; priceCents: number; paidCents: number };
// cancelled registrations are in the rows, but not in the totals
type Totals = Sum & { byMethod: Array<Sum & { paymentMethod: PaymentMethod }> };

type EventDetailPayload = {
  event: { name: string };
  registrations: RegistrationRow[];
  totals: Totals;
};

const MAIN_SHEET = "Competitors";

export default function EventCompetitorsPage() {
  const t = useT();
  const params = useParams<{ eventId: string }>();
  const router = useRouter();
  const eventId = params.eventId;
  const [loading, setLoading] = useState(true);
  const [rows, setRows] = useState<RegistrationRow[]>([]);
  const [totals, setTotals] = useState<Totals>({ count: 0, priceCents: 0, paidCents: 0, byMethod: [] });
  const [showCancelled, setShowCancelled] = useState(false);
  const [apiMessage, contextHolder] = message.useMessage();
  const setEventName = useSetEventName();

  const activeRows = useMemo(() => rows.filter((row) => !row.cancelled), [rows]);

  async function loadCompetitors() {
    setLoading(true);
    const response = await fetch(`/api/admin/events/${encodeURIComponent(eventId)}`, { cache: "no-store" });
    if (!response.ok) {
      apiMessage.error(t("events.detailLoadError"));
      setLoading(false);
      return;
    }

    const payload = (await response.json()) as EventDetailPayload;
    setRows(payload.registrations);
    setTotals(payload.totals);
    setEventName(payload.event.name);
    setLoading(false);
  }

  // A registration keeps the ids the tablet sent even when the portal no longer has what they
  // name: then there is an id without a name.
  const named = (id: string | null, name: string | null) => (id ? (name ?? t("events.unknown")) : "");
  const lastName = (row: RegistrationRow) => row.lastName ?? t("events.unknown");
  const methodName = (method: PaymentMethod) => t(`events.paymentMethod.${method}`);

  function toSheetRow(row: RegistrationRow) {
    const payingGroup = named(row.paymentGroupId, row.paymentGroupName);
    return {
      [t("events.eolNumber")]: row.eolCode,
      [t("events.firstName")]: row.firstName ?? "",
      [t("events.lastName")]: lastName(row),
      [t("events.selectedCourse")]: named(row.courseId, row.courseName),
      [t("events.price")]: centsToEuros(row.priceCents),
      [t("events.pricePaid")]: centsToEuros(row.paidCents),
      [t("events.paymentMethod")]: methodName(row.paymentMethod),
      [t("events.payingGroup")]: row.withoutVoucher ? `${payingGroup} (${t("events.withoutVoucher")})` : payingGroup,
    };
  }

  function exportExcel() {
    const wb = XLSX.utils.book_new();
    XLSX.utils.book_append_sheet(wb, XLSX.utils.json_to_sheet(activeRows.map(toSheetRow)), MAIN_SHEET);

    // One more sheet per group that paid, by the group's id: two groups may have the same name.
    const byGroup = new Map<string, RegistrationRow[]>();
    for (const row of activeRows) {
      if (row.paymentGroupId) {
        byGroup.set(row.paymentGroupId, [...(byGroup.get(row.paymentGroupId) ?? []), row]);
      }
    }
    const groups = [...byGroup.values()]
      .map((groupRows) => ({ name: named(groupRows[0].paymentGroupId, groupRows[0].paymentGroupName), groupRows }))
      .sort((a, b) => a.name.localeCompare(b.name));
    const sheetNames = uniqueSheetNames(groups.map((group) => group.name), [MAIN_SHEET]);
    groups.forEach(({ groupRows }, index) => {
      XLSX.utils.book_append_sheet(wb, XLSX.utils.json_to_sheet(groupRows.map(toSheetRow)), sheetNames[index]);
    });

    XLSX.writeFile(wb, `competitors-${eventId}.xlsx`);
  }

  useEffect(() => {
    loadCompetitors();
  }, [eventId]);

  return (
    <>
      {contextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("events.competitorsSubtitle")}</Paragraph>
          <Space>
            <Button onClick={() => router.push("/dashboard/events")}>{t("events.back")}</Button>
            <Button onClick={loadCompetitors}>{t("events.refresh")}</Button>
            <Button icon={<DownloadOutlined />} disabled={activeRows.length === 0} onClick={exportExcel}>
              {t("events.exportExcel")}
            </Button>
            <Checkbox checked={showCancelled} onChange={(event) => setShowCancelled(event.target.checked)}>
              {t("events.showCancelled")} ({rows.length - activeRows.length})
            </Checkbox>
          </Space>
          <Table
            loading={loading}
            rowKey={(row) => row.eolCode}
            dataSource={showCancelled ? rows : activeRows}
            pagination={{ pageSize: 25 }}
            locale={{ emptyText: t("events.competitorsEmpty") }}
            scroll={{ x: 1280 }}
            summary={() => (
              <>
                <Table.Summary.Row>
                  <Table.Summary.Cell index={0} colSpan={4}>
                    <strong>{t("events.total")}: {totals.count}</strong>
                  </Table.Summary.Cell>
                  <Table.Summary.Cell index={4}>
                    <strong>{formatCents(totals.priceCents)}</strong>
                  </Table.Summary.Cell>
                  <Table.Summary.Cell index={5}>
                    <strong>{formatCents(totals.paidCents)}</strong>
                  </Table.Summary.Cell>
                  <Table.Summary.Cell index={6} colSpan={3} />
                </Table.Summary.Row>
                {totals.byMethod.map((method) => (
                  <Table.Summary.Row key={method.paymentMethod}>
                    <Table.Summary.Cell index={0} colSpan={4}>
                      {methodName(method.paymentMethod)}: {method.count}
                    </Table.Summary.Cell>
                    <Table.Summary.Cell index={4}>{formatCents(method.priceCents)}</Table.Summary.Cell>
                    <Table.Summary.Cell index={5}>{formatCents(method.paidCents)}</Table.Summary.Cell>
                    <Table.Summary.Cell index={6} colSpan={3} />
                  </Table.Summary.Row>
                ))}
              </>
            )}
            columns={[
              { title: t("events.eolNumber"), dataIndex: "eolCode", key: "eolCode", width: 140 },
              { title: t("events.firstName"), dataIndex: "firstName", key: "firstName", width: 160 },
              { title: t("events.lastName"), key: "lastName", width: 160, render: (_: unknown, row: RegistrationRow) => lastName(row) },
              {
                title: t("events.selectedCourse"),
                key: "courseName",
                width: 180,
                render: (_: unknown, row: RegistrationRow) => named(row.courseId, row.courseName),
              },
              {
                title: t("events.price"),
                dataIndex: "priceCents",
                key: "priceCents",
                width: 120,
                render: (value: number) => formatCents(value),
              },
              {
                title: t("events.pricePaid"),
                dataIndex: "paidCents",
                key: "paidCents",
                width: 120,
                render: (value: number) => formatCents(value),
              },
              {
                title: t("events.paymentMethod"),
                dataIndex: "paymentMethod",
                key: "paymentMethod",
                width: 150,
                render: (value: PaymentMethod) => methodName(value),
              },
              {
                title: t("events.payingGroup"),
                key: "payingGroup",
                width: 200,
                render: (_: unknown, row: RegistrationRow) => (
                  <Space size={4} wrap>
                    {named(row.paymentGroupId, row.paymentGroupName)}
                    {row.withoutVoucher && <Tag color="orange">{t("events.withoutVoucher")}</Tag>}
                  </Space>
                ),
              },
              {
                title: "",
                key: "paymentStatus",
                width: 110,
                render: (_: unknown, row: RegistrationRow) =>
                  row.cancelled
                    ? <Tag>{t("events.cancelled")}</Tag>
                    : row.priceCents === row.paidCents
                      ? <Badge status="success" text="OK" />
                      : <Badge status="warning" text="!" />,
              },
            ]}
          />
        </Space>
      </Card>
    </>
  );
}
