"use client";

import { Alert, Button, Card, Input, Popconfirm, Space, Statistic, Table, Tag, message } from "antd";
import Paragraph from "antd/es/typography/Paragraph";
import Text from "antd/es/typography/Text";
import Title from "antd/es/typography/Title";
import { useEffect, useState } from "react";
import { useT } from "@/lib/i18n-client";

type DeviceRow = {
  id: string;
  name: string;
  status: "pending" | "active" | "revoked";
  pairingExpiresAt: string | null;
  pairedAt: string | null;
  lastSeenAt: string | null;
  appVersion: string | null;
  platform: string | null;
  pendingCount: number | null;
  lastError: string | null;
};

type ProblemRow = {
  position: number;
  receivedAt: string;
  deviceName: string;
  type: string;
  status: "failed" | "skipped";
  note: string | null;
  payload: unknown;
};

type IssuedCode = { deviceName: string; pairingCode: string; pairingExpiresAt: string };

const STATUS_COLOR = { pending: "gold", active: "green", revoked: "red" } as const;

// shown as K7QM-2XPD; the tablet sends it without the dash
function formatCode(code: string) {
  return `${code.slice(0, 4)}-${code.slice(4)}`;
}

export default function DevicesPage() {
  const t = useT();
  const [messageApi, contextHolder] = message.useMessage();
  const [rows, setRows] = useState<DeviceRow[]>([]);
  const [problems, setProblems] = useState<ProblemRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [deviceName, setDeviceName] = useState("");
  const [issued, setIssued] = useState<IssuedCode | null>(null);

  function formatDateTime(value: string | null) {
    return value ? new Date(value).toLocaleString() : t("devices.never");
  }

  async function loadDevices() {
    setLoading(true);
    const response = await fetch("/api/admin/devices", { cache: "no-store" });
    const problemsResponse = await fetch("/api/admin/devices/problems", { cache: "no-store" });
    if (response.ok && problemsResponse.ok) {
      setRows(((await response.json()) as { devices: DeviceRow[] }).devices);
      setProblems(((await problemsResponse.json()) as { problems: ProblemRow[] }).problems);
    } else {
      messageApi.error(t("devices.requestFailed"));
    }
    setLoading(false);
  }

  async function registerDevice() {
    const name = deviceName.trim();
    if (!name) {
      return;
    }

    setSubmitting(true);
    const response = await fetch("/api/admin/devices", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name }),
    });
    setSubmitting(false);
    if (!response.ok) {
      messageApi.error(t(response.status === 409 ? "devices.nameTaken" : "devices.requestFailed"));
      return;
    }

    const created = (await response.json()) as { device: { name: string }; pairingCode: string; pairingExpiresAt: string };
    setIssued({ deviceName: created.device.name, pairingCode: created.pairingCode, pairingExpiresAt: created.pairingExpiresAt });
    setDeviceName("");
    await loadDevices();
  }

  async function issueCode(row: DeviceRow) {
    const response = await fetch(`/api/admin/devices/${row.id}/pairing-code`, { method: "POST" });
    if (!response.ok) {
      messageApi.error(t("devices.requestFailed"));
      return;
    }
    const code = (await response.json()) as { pairingCode: string; pairingExpiresAt: string };
    setIssued({ deviceName: row.name, ...code });
    await loadDevices();
  }

  async function revoke(row: DeviceRow) {
    const response = await fetch(`/api/admin/devices/${row.id}/revoke`, { method: "POST" });
    if (!response.ok) {
      messageApi.error(t("devices.requestFailed"));
    }
    await loadDevices();
  }

  useEffect(() => {
    loadDevices();
  }, []);

  return (
    <Space direction="vertical" size={16} style={{ width: "100%" }}>
      {contextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Title level={3} style={{ margin: 0 }}>
            {t("devices.title")}
          </Title>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("devices.subtitle")}</Paragraph>
          <Space wrap>
            <Input
              value={deviceName}
              onChange={(event) => setDeviceName(event.target.value)}
              onPressEnter={registerDevice}
              placeholder={t("devices.deviceName")}
              maxLength={100}
              style={{ width: 260 }}
            />
            <Button type="primary" loading={submitting} onClick={registerDevice}>
              {t("devices.register")}
            </Button>
            <Button onClick={loadDevices}>{t("devices.refresh")}</Button>
            <Statistic title={t("devices.total")} value={rows.length} style={{ display: "flex", gap: 8, alignItems: "baseline" }} />
          </Space>
        </Space>
      </Card>

      {issued ? (
        <Alert
          type="success"
          showIcon
          closable
          onClose={() => setIssued(null)}
          message={`${t("devices.codeTitle")}: ${issued.deviceName}`}
          description={
            <Space direction="vertical">
              <Text code style={{ fontSize: 28 }}>
                {formatCode(issued.pairingCode)}
              </Text>
              <Text type="secondary">
                {t("devices.codeHint")} ({formatDateTime(issued.pairingExpiresAt)})
              </Text>
              <Button size="small" onClick={() => navigator.clipboard.writeText(formatCode(issued.pairingCode))}>
                {t("devices.copyCode")}
              </Button>
            </Space>
          }
        />
      ) : null}

      <Card>
        <Table
          loading={loading}
          rowKey={(row) => row.id}
          dataSource={rows}
          pagination={{ pageSize: 25 }}
          locale={{ emptyText: t("devices.empty") }}
          columns={[
            { title: t("devices.deviceName"), dataIndex: "name", key: "name", width: 220 },
            {
              title: t("devices.status"),
              key: "status",
              width: 220,
              render: (_, row) => (
                <Space direction="vertical" size={0}>
                  <Tag color={STATUS_COLOR[row.status]}>{t(`devices.status.${row.status}`)}</Tag>
                  {row.pairingExpiresAt && new Date(row.pairingExpiresAt) > new Date() ? (
                    <Text type="secondary">{t("devices.codeWaiting")}</Text>
                  ) : null}
                </Space>
              ),
            },
            {
              title: t("devices.appVersion"),
              key: "appVersion",
              width: 160,
              render: (_, row) => [row.appVersion, row.platform].filter(Boolean).join(" / ") || "-",
            },
            { title: t("devices.pending"), dataIndex: "pendingCount", key: "pendingCount", width: 110 },
            {
              title: t("devices.lastError"),
              dataIndex: "lastError",
              key: "lastError",
              render: (value: string | null) =>
                value ? <Text type="danger">{value}</Text> : <Text type="secondary">{t("devices.noError")}</Text>,
            },
            {
              title: t("devices.lastSeen"),
              dataIndex: "lastSeenAt",
              key: "lastSeenAt",
              width: 200,
              render: (value: string | null) => formatDateTime(value),
            },
            {
              title: t("devices.actions"),
              key: "actions",
              width: 260,
              render: (_, row) => (
                <Space>
                  <Button size="small" onClick={() => issueCode(row)}>
                    {t("devices.newCode")}
                  </Button>
                  {row.status === "revoked" ? null : (
                    <Popconfirm title={t("devices.revokeConfirm")} onConfirm={() => revoke(row)}>
                      <Button size="small" danger>
                        {t("devices.revoke")}
                      </Button>
                    </Popconfirm>
                  )}
                </Space>
              ),
            },
          ]}
        />
      </Card>

      <Card>
        <Title level={4} style={{ marginTop: 0 }}>
          {t("devices.problems.title")}
        </Title>
        <Paragraph style={{ color: "#595959" }}>{t("devices.problems.subtitle")}</Paragraph>
        <Table
          loading={loading}
          rowKey={(row) => row.position}
          dataSource={problems}
          pagination={{ pageSize: 25 }}
          locale={{ emptyText: t("devices.problems.empty") }}
          columns={[
            {
              title: t("devices.problems.received"),
              dataIndex: "receivedAt",
              key: "receivedAt",
              width: 200,
              render: (value: string) => formatDateTime(value),
            },
            { title: t("devices.deviceName"), dataIndex: "deviceName", key: "deviceName", width: 180 },
            { title: t("devices.problems.type"), dataIndex: "type", key: "type", width: 200 },
            {
              title: t("devices.problems.note"),
              key: "note",
              width: 320,
              render: (_, row) => (
                <Space direction="vertical" size={0}>
                  <Tag color={row.status === "failed" ? "red" : "gold"}>{t(`devices.problems.${row.status}`)}</Tag>
                  {row.note}
                </Space>
              ),
            },
            {
              title: t("devices.problems.payload"),
              key: "payload",
              render: (_, row) => (
                <Text code style={{ wordBreak: "break-all" }}>
                  {JSON.stringify(row.payload)}
                </Text>
              ),
            },
          ]}
        />
      </Card>
    </Space>
  );
}
