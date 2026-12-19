"use client";

import { Button, Card, Checkbox, Input, InputNumber, Modal, Space, Statistic, Switch, Table, Tag, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import Paragraph from "antd/es/typography/Paragraph";
import Title from "antd/es/typography/Title";
import { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { useT } from "@/lib/i18n-client";
import { formatCents, optionalEurosToCents } from "@/lib/money";

type PaymentGroupRow = {
  paymentGroupId: string;
  name: string;
  colorHex: string | null;
  priceOverrideCents: number | null;
  autoFromRegistrations: boolean;
  usesVouchers: boolean;
  competitorsCount: number;
};

export default function PaymentGroupsPage() {
  const t = useT();
  const router = useRouter();
  const [rows, setRows] = useState<PaymentGroupRow[]>([]);
  const [loading, setLoading] = useState(true);

  const [modalOpen, setModalOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [groupName, setGroupName] = useState("");
  const [colorHex, setColorHex] = useState("");
  const [globalPriceOverride, setGlobalPriceOverrideCents] = useState<number | null>(null);
  const [autoFromRegistrations, setAutoFromRegistrations] = useState(false);
  const [usesVouchers, setUsesVouchers] = useState(false);
  const [sortOrder, setSortOrder] = useState(0);

  const [apiMessage, contextHolder] = message.useMessage();

  async function loadGroups() {
    setLoading(true);
    const response = await fetch("/api/admin/payment-groups", { cache: "no-store" });
    if (!response.ok) {
      apiMessage.error(t("paymentGroups.saveError"));
      setLoading(false);
      return;
    }
    const payload = (await response.json()) as { paymentGroups: PaymentGroupRow[] };
    setRows(payload.paymentGroups);
    setLoading(false);
  }

  useEffect(() => {
    loadGroups();
  }, []);

  function openCreateModal() {
    setGroupName("");
    setColorHex("");
    setGlobalPriceOverrideCents(null);
    setAutoFromRegistrations(false);
    setUsesVouchers(false);
    setSortOrder(0);
    setModalOpen(true);
  }

  async function createGroup() {
    const name = groupName.trim();
    const priceOverrideCents = optionalEurosToCents(autoFromRegistrations ? null : globalPriceOverride);
    if (!name || priceOverrideCents === "invalid") {
      apiMessage.error(t("paymentGroups.invalid"));
      return;
    }

    setSaving(true);
    try {
      const response = await fetch("/api/admin/payment-groups", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          name,
          colorHex: colorHex.trim() || null,
          priceOverrideCents,
          autoFromRegistrations,
          usesVouchers: !autoFromRegistrations && usesVouchers,
          sortOrder,
        }),
      });

      if (!response.ok) {
        apiMessage.error(t("paymentGroups.saveError"));
        setSaving(false);
        return;
      }

      const body = (await response.json()) as { paymentGroupId: string };
      apiMessage.success(t("paymentGroups.saveSuccess"));
      setModalOpen(false);
      setSaving(false);
      router.push(`/dashboard/payment-groups/${encodeURIComponent(body.paymentGroupId)}/settings`);
    } catch {
      apiMessage.error(t("paymentGroups.saveError"));
      setSaving(false);
    }
  }


  const groupsColumns: ColumnsType<PaymentGroupRow> = [
    {
      title: t("paymentGroups.name"),
      dataIndex: "name",
      key: "name",
      render: (value: string, row) => (
        <Space size={8}>
          {value}
          {row.autoFromRegistrations && <Tag color="blue">{t("paymentGroups.autoTag")}</Tag>}
          {row.usesVouchers && <Tag color="gold">{t("paymentGroups.vouchers")}</Tag>}
        </Space>
      ),
    },
    {
      title: t("paymentGroups.color"),
      dataIndex: "colorHex",
      key: "colorHex",
      width: 150,
      render: (value: string | null) =>
        value ? (
          <Space size={8}>
            <span
              style={{
                width: 16,
                height: 16,
                borderRadius: 4,
                border: "1px solid #d9d9d9",
                backgroundColor: value,
                display: "inline-block",
              }}
            />
            {value}
          </Space>
        ) : (
          "-"
        ),
    },
    {
      title: t("paymentGroups.globalPriceOverride"),
      dataIndex: "priceOverrideCents",
      key: "priceOverrideCents",
      width: 220,
      render: (value: number | null) => formatCents(value),
    },
    {
      title: t("paymentGroups.competitorsCount"),
      dataIndex: "competitorsCount",
      key: "competitorsCount",
      width: 140,
    },
    {
      title: t("paymentGroups.actions"),
      key: "actions",
      width: 200,
      render: (_, row) => (
        <Button onClick={() => router.push(`/dashboard/payment-groups/${encodeURIComponent(row.paymentGroupId)}/settings`)}>
            {t("paymentGroups.edit")}
          </Button>
      ),
    },
  ];

  return (
    <Space direction="vertical" size={16} style={{ width: "100%" }}>
      {contextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Title level={3} style={{ margin: 0 }}>
            {t("paymentGroups.title")}
          </Title>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("paymentGroups.subtitle")}</Paragraph>
          <Space>
            <Button type="primary" onClick={openCreateModal}>
              {t("paymentGroups.add")}
            </Button>
            <Button onClick={loadGroups}>{t("paymentGroups.refresh")}</Button>
            <Statistic title={t("paymentGroups.total")} value={rows.length} style={{ display: "flex", gap: 8, alignItems: "baseline" }} />
          </Space>
        </Space>
      </Card>

      <Card>
        <Table
          loading={loading}
          rowKey={(row) => row.paymentGroupId}
          dataSource={rows}
          pagination={{ pageSize: 25 }}
          locale={{ emptyText: t("paymentGroups.empty") }}
          columns={groupsColumns}
        />
      </Card>

      <Modal
        width={520}
        open={modalOpen}
        title={t("paymentGroups.modalCreateTitle")}
        okText={t("paymentGroups.save")}
        cancelText={t("paymentGroups.cancel")}
        onOk={createGroup}
        confirmLoading={saving}
        onCancel={() => setModalOpen(false)}
      >
        <Space direction="vertical" style={{ width: "100%" }} size={16}>
          <Input
            value={groupName}
            onChange={(event) => setGroupName(event.target.value)}
            placeholder={t("paymentGroups.name")}
          />
          <Input
            value={colorHex}
            onChange={(event) => setColorHex(event.target.value.toUpperCase())}
            placeholder={t("paymentGroups.color")}
            maxLength={7}
            allowClear
          />
          <Checkbox checked={autoFromRegistrations} onChange={(event) => setAutoFromRegistrations(event.target.checked)}>
            {t("paymentGroups.autoFromRegistrations")}
          </Checkbox>
          {autoFromRegistrations && (
            <Paragraph style={{ margin: 0, color: "#595959", fontSize: 12 }}>{t("paymentGroups.autoHint")}</Paragraph>
          )}
          <Space>
            <Switch checked={!autoFromRegistrations && usesVouchers} disabled={autoFromRegistrations} onChange={setUsesVouchers} />
            {t("paymentGroups.usesVouchers")}
          </Space>
          {!autoFromRegistrations && usesVouchers && (
            <Paragraph style={{ margin: 0, color: "#595959", fontSize: 12 }}>{t("paymentGroups.usesVouchersHint")}</Paragraph>
          )}
          <Space.Compact style={{ width: "100%" }}>
            <Input style={{ width: 40, pointerEvents: "none", textAlign: "center" }} value="€" readOnly tabIndex={-1} />
            <InputNumber
              value={autoFromRegistrations ? null : globalPriceOverride}
              disabled={autoFromRegistrations}
              min={0}
              precision={2}
              onChange={(value) => setGlobalPriceOverrideCents(typeof value === "number" ? value : null)}
              placeholder={t("paymentGroups.globalPriceOverride")}
              style={{ width: "100%" }}
            />
          </Space.Compact>
          <InputNumber
            value={sortOrder}
            precision={0}
            onChange={(value) => setSortOrder(typeof value === "number" ? value : 0)}
            placeholder={t("paymentGroups.sortOrder")}
            style={{ width: "100%" }}
            addonBefore={t("paymentGroups.sortOrder")}
          />
        </Space>
      </Modal>
    </Space>
  );
}
