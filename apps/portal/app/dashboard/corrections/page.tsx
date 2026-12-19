"use client";

import { Button, Card, Popconfirm, Space, Table, Tabs, Tag, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import Paragraph from "antd/es/typography/Paragraph";
import Title from "antd/es/typography/Title";
import { useEffect, useState } from "react";
import * as XLSX from "xlsx";
import { useT } from "@/lib/i18n-client";

type Tab = "open" | "new" | "history";

type CorrectionRow = {
  id: string;
  eolCode: string;
  firstName: string;
  lastName: string;
  field: "gender" | "birth";
  value: string;
  registerValue: string | null;
  registerChanged: boolean;
  status: "open" | "resolved" | "dismissed";
  correctedAt: string;
  deviceName: string | null;
  resolvedAt: string | null;
  resolvedBy: string | null;
};

type DeskAddedRow = {
  eolCode: string;
  gender: string | null;
  birth: string | null;
  firstEvent: string | null;
  reserved: boolean;
};

const NONE = "—";

export default function CorrectionsPage() {
  const t = useT();
  const [messageApi, contextHolder] = message.useMessage();
  const [tab, setTab] = useState<Tab>("open");
  const [corrections, setCorrections] = useState<CorrectionRow[]>([]);
  const [deskAdded, setDeskAdded] = useState<DeskAddedRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [importing, setImporting] = useState(false);

  async function load(which: Tab) {
    setLoading(true);
    const response = await fetch(`/api/admin/corrections?tab=${which}`, { cache: "no-store" });
    if (response.ok) {
      const { rows } = await response.json();
      if (which === "new") {
        setDeskAdded(rows);
      } else {
        setCorrections(rows);
      }
    } else {
      messageApi.error(t("corrections.requestFailed"));
    }
    setLoading(false);
  }

  useEffect(() => {
    load(tab);
  }, [tab]);

  // the menu shows how many are open
  async function reload() {
    window.dispatchEvent(new Event("corrections-changed"));
    await load(tab);
  }

  async function importNow() {
    setImporting(true);
    const response = await fetch("/api/admin/competitors/import-source", { method: "POST" });
    setImporting(false);
    if (response.ok) {
      messageApi.success(t("competitors.importSuccess"));
    } else {
      messageApi.error(t("competitors.importError"));
    }
    await reload();
  }

  async function dismiss(row: CorrectionRow) {
    const response = await fetch(`/api/admin/corrections/${row.id}`, { method: "DELETE" });
    if (!response.ok) {
      messageApi.error(t("corrections.requestFailed"));
    }
    await reload();
  }

  const fieldName = (row: CorrectionRow) => t(`corrections.field.${row.field}`);
  const shown = (field: "gender" | "birth", value: string | null) =>
    value === null ? NONE : field === "gender" ? t(`competitors.gender.${value as "male" | "female"}`) : value;
  const dateTime = (value: string | null) => (value ? new Date(value).toLocaleString() : NONE);

  function exportExcel() {
    const data = corrections.map((row) => ({
      [t("competitors.eolNumber")]: row.eolCode,
      [t("competitors.firstName")]: row.firstName,
      [t("competitors.lastName")]: row.lastName,
      [t("corrections.field")]: fieldName(row),
      [t("corrections.registerValue")]: shown(row.field, row.registerValue),
      [t("corrections.deskValue")]: shown(row.field, row.value),
      [t("corrections.correctedAt")]: dateTime(row.correctedAt),
      [t("corrections.device")]: row.deviceName ?? "",
    }));
    const wb = XLSX.utils.book_new();
    XLSX.utils.book_append_sheet(wb, XLSX.utils.json_to_sheet(data), "Corrections");
    XLSX.writeFile(wb, "corrections.xlsx");
  }

  const correctionColumns: ColumnsType<CorrectionRow> = [
    { title: t("competitors.eolNumber"), dataIndex: "eolCode", key: "eolCode", width: 120 },
    { title: t("competitors.fullName"), key: "name", render: (_, row) => `${row.firstName} ${row.lastName}`.trim() || NONE },
    { title: t("corrections.field"), key: "field", width: 120, render: (_, row) => fieldName(row) },
    {
      title: t("corrections.registerValue"),
      key: "registerValue",
      render: (_, row) => (
        <Space>
          {shown(row.field, row.registerValue)}
          {tab === "open" && row.registerChanged ? <Tag color="orange">{t("corrections.registerChanged")}</Tag> : null}
        </Space>
      ),
    },
    { title: t("corrections.deskValue"), key: "value", render: (_, row) => <strong>{shown(row.field, row.value)}</strong> },
    { title: t("corrections.correctedAt"), key: "correctedAt", width: 190, render: (_, row) => dateTime(row.correctedAt) },
    { title: t("corrections.device"), key: "device", width: 160, render: (_, row) => row.deviceName ?? NONE },
    ...(tab === "history"
      ? ([
          {
            title: t("corrections.closed"),
            key: "closed",
            width: 300,
            render: (_, row) => (
              <Space>
                <Tag color={row.status === "dismissed" ? "red" : "green"}>
                  {t(`corrections.status.${row.status === "dismissed" ? "dismissed" : "resolved"}`)}
                </Tag>
                {dateTime(row.resolvedAt)}
              </Space>
            ),
          },
          {
            title: t("corrections.closedBy"),
            key: "closedBy",
            width: 160,
            render: (_, row) =>
              row.resolvedBy === "import" || row.resolvedBy === "register" ? t("corrections.byRegister") : (row.resolvedBy ?? NONE),
          },
        ] satisfies ColumnsType<CorrectionRow>)
      : ([
          {
            title: t("corrections.actions"),
            key: "actions",
            width: 140,
            render: (_, row) => (
              <Popconfirm title={t("corrections.dismissConfirm")} onConfirm={() => dismiss(row)}>
                <Button size="small" danger>
                  {t("corrections.dismiss")}
                </Button>
              </Popconfirm>
            ),
          },
        ] satisfies ColumnsType<CorrectionRow>)),
  ];

  const deskAddedColumns: ColumnsType<DeskAddedRow> = [
    { title: t("competitors.eolNumber"), dataIndex: "eolCode", key: "eolCode", width: 160 },
    { title: t("competitors.gender"), key: "gender", width: 140, render: (_, row) => shown("gender", row.gender) },
    { title: t("corrections.birthYear"), key: "birth", width: 140, render: (_, row) => row.birth ?? NONE },
    { title: t("corrections.firstEvent"), key: "firstEvent", render: (_, row) => row.firstEvent ?? NONE },
    {
      title: t("corrections.code"),
      key: "code",
      width: 200,
      render: (_, row) => t(row.reserved ? "corrections.code.reserved" : "corrections.code.typed"),
    },
  ];

  return (
    <Space direction="vertical" size={16} style={{ width: "100%" }}>
      {contextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Title level={3} style={{ margin: 0 }}>
            {t("corrections.title")}
          </Title>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("corrections.subtitle")}</Paragraph>
          <Space wrap>
            <Button type="primary" loading={importing} onClick={importNow}>
              {t("corrections.importNow")}
            </Button>
            <Button disabled={tab !== "open" || corrections.length === 0} onClick={exportExcel}>
              {t("corrections.exportExcel")}
            </Button>
          </Space>
        </Space>
      </Card>

      <Card>
        <Tabs
          activeKey={tab}
          onChange={(key) => {
            // not the other tab's rows while this one loads
            setCorrections([]);
            setTab(key as Tab);
          }}
          items={[
            { key: "open", label: t("corrections.tab.open") },
            { key: "new", label: t("corrections.tab.new") },
            { key: "history", label: t("corrections.tab.history") },
          ]}
        />
        {tab === "new" ? (
          <Table
            loading={loading}
            rowKey={(row) => row.eolCode}
            dataSource={deskAdded}
            pagination={{ pageSize: 25 }}
            locale={{ emptyText: t("corrections.empty") }}
            columns={deskAddedColumns}
          />
        ) : (
          <Table
            loading={loading}
            rowKey={(row) => row.id}
            dataSource={corrections}
            pagination={{ pageSize: 25 }}
            locale={{ emptyText: t("corrections.empty") }}
            columns={correctionColumns}
          />
        )}
      </Card>
    </Space>
  );
}
