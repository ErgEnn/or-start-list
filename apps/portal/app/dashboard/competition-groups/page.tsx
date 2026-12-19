"use client";

import { Button, Card, Form, Input, InputNumber, Modal, Popconfirm, Select, Space, Statistic, Table, message } from "antd";
import type { ColumnsType } from "antd/es/table";
import Paragraph from "antd/es/typography/Paragraph";
import Title from "antd/es/typography/Title";
import { useEffect, useState } from "react";
import { useT } from "@/lib/i18n-client";
import { centsToEuros, eurosToCents, formatCents } from "@/lib/money";

type CompetitionGroupRow = {
  id: string;
  name: string;
  gender: "male" | "female" | null;
  minBirthYear: number | null;
  maxBirthYear: number | null;
  priceCents: number;
};

// the form works in euros; the API in cents
type FormValues = {
  name: string;
  gender?: "male" | "female" | null;
  minBirthYear?: number | null;
  maxBirthYear?: number | null;
  price: number;
};

function displayNumber(value: number | null) {
  return value === null ? "-" : value;
}

export default function CompetitionGroupsPage() {
  const t = useT();

  function displayGender(value: "male" | "female" | null) {
    if (value === "male") {
      return t("competitionGroups.genderMale");
    }
    if (value === "female") {
      return t("competitionGroups.genderFemale");
    }
    return "-";
  }
  const [rows, setRows] = useState<CompetitionGroupRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [modalOpen, setModalOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [messageApi, contextHolder] = message.useMessage();
  const [form] = Form.useForm<FormValues>();

  async function loadRows() {
    setLoading(true);
    try {
      const response = await fetch("/api/admin/competition-groups", { cache: "no-store" });
      const payload = (await response.json()) as { competitionGroups: CompetitionGroupRow[] };
      setRows(payload.competitionGroups ?? []);
    } finally {
      setLoading(false);
    }
  }

  function openAddModal() {
    setEditingId(null);
    form.setFieldsValue({
      name: "",
      gender: null,
      minBirthYear: null,
      maxBirthYear: null,
      price: 0,
    });
    setModalOpen(true);
  }

  function openEditModal(row: CompetitionGroupRow) {
    setEditingId(row.id);
    form.setFieldsValue({
      name: row.name,
      gender: row.gender,
      minBirthYear: row.minBirthYear,
      maxBirthYear: row.maxBirthYear,
      price: centsToEuros(row.priceCents),
    });
    setModalOpen(true);
  }

  async function handleSave() {
    const values = await form.validateFields();
    setSubmitting(true);
    try {
      const response = await fetch(
        editingId
          ? `/api/admin/competition-groups/${encodeURIComponent(editingId)}`
          : "/api/admin/competition-groups",
        {
          method: editingId ? "PUT" : "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            name: values.name.trim(),
            gender: values.gender ?? null,
            minBirthYear: values.minBirthYear ?? null,
            maxBirthYear: values.maxBirthYear ?? null,
            priceCents: eurosToCents(values.price),
          }),
        },
      );

      if (response.status === 409) {
        messageApi.error(t("competitionGroups.conflict"));
        return;
      }
      if (!response.ok) {
        throw new Error(`Save failed (${response.status})`);
      }

      messageApi.success(t("competitionGroups.saveSuccess"));
      setModalOpen(false);
      form.resetFields();
      await loadRows();
    } catch {
      messageApi.error(t("competitionGroups.saveError"));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleDelete(id: string) {
    try {
      const response = await fetch(`/api/admin/competition-groups/${encodeURIComponent(id)}`, { method: "DELETE" });
      if (!response.ok) {
        throw new Error(`Delete failed (${response.status})`);
      }
      messageApi.success(t("competitionGroups.deleteSuccess"));
      await loadRows();
      if (editingId === id) {
        setModalOpen(false);
        setEditingId(null);
        form.resetFields();
      }
    } catch {
      messageApi.error(t("competitionGroups.deleteError"));
    }
  }

  useEffect(() => {
    loadRows();
  }, []);

  const columns: ColumnsType<CompetitionGroupRow> = [
    { title: t("competitionGroups.name"), dataIndex: "name", key: "name", width: 240 },
    {
      title: t("competitionGroups.gender"),
      dataIndex: "gender",
      key: "gender",
      width: 140,
      render: (value: "male" | "female" | null) => displayGender(value),
    },
    {
      title: t("competitionGroups.minYear"),
      dataIndex: "minBirthYear",
      key: "minBirthYear",
      width: 120,
      render: (value: number | null) => displayNumber(value),
    },
    {
      title: t("competitionGroups.maxYear"),
      dataIndex: "maxBirthYear",
      key: "maxBirthYear",
      width: 120,
      render: (value: number | null) => displayNumber(value),
    },
    {
      title: t("competitionGroups.price"),
      dataIndex: "priceCents",
      key: "priceCents",
      width: 140,
      render: (value: number) => formatCents(value),
    },
    {
      title: t("competitionGroups.actions"),
      key: "actions",
      width: 120,
      render: (_, row) => (
        <Popconfirm
          title={t("competitionGroups.deleteTitle")}
          description={t("competitionGroups.deleteDescription")}
          okText={t("competitionGroups.delete")}
          cancelText={t("competitionGroups.cancel")}
          onConfirm={() => handleDelete(row.id)}
        >
          <Button
            danger
            size="small"
            onClick={(event) => {
              event.stopPropagation();
            }}
          >
            {t("competitionGroups.delete")}
          </Button>
        </Popconfirm>
      ),
    },
  ];

  return (
    <Space direction="vertical" size={16} style={{ width: "100%" }}>
      {contextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Title level={3} style={{ margin: 0 }}>
            {t("competitionGroups.title")}
          </Title>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("competitionGroups.subtitle")}</Paragraph>
          <Space>
            <Button type="primary" onClick={openAddModal}>
              {t("competitionGroups.add")}
            </Button>
            <Button onClick={loadRows}>{t("competitionGroups.refresh")}</Button>
            <Statistic title={t("competitionGroups.total")} value={rows.length} style={{ display: "flex", gap: 8, alignItems: "baseline" }} />
          </Space>
        </Space>
      </Card>

      <Card>
        <Table
          loading={loading}
          rowKey={(row) => row.id}
          dataSource={rows}
          pagination={{ pageSize: 25 }}
          locale={{ emptyText: t("competitionGroups.empty") }}
          columns={columns}
          onRow={(row) => ({
            onClick: () => openEditModal(row),
            style: { cursor: "pointer" },
          })}
        />
      </Card>

      <Modal
        title={editingId ? t("competitionGroups.modalEditTitle") : t("competitionGroups.modalCreateTitle")}
        open={modalOpen}
        onOk={handleSave}
        confirmLoading={submitting}
        okText={t("competitionGroups.save")}
        cancelText={t("competitionGroups.cancel")}
        onCancel={() => {
          if (submitting) {
            return;
          }
          setModalOpen(false);
          setEditingId(null);
          form.resetFields();
        }}
        footer={(_, { OkBtn, CancelBtn }) => (
          <div style={{ display: "flex", width: "100%", justifyContent: "space-between" }}>
            <span>
              {editingId ? (
                <Popconfirm
                  title={t("competitionGroups.deleteTitle")}
                  description={t("competitionGroups.deleteDescription")}
                  okText={t("competitionGroups.delete")}
                  cancelText={t("competitionGroups.cancel")}
                  onConfirm={() => handleDelete(editingId)}
                >
                  <Button danger>{t("competitionGroups.delete")}</Button>
                </Popconfirm>
              ) : null}
            </span>
            <Space>
              <CancelBtn />
              <OkBtn />
            </Space>
          </div>
        )}
      >
        <Form form={form} layout="vertical" disabled={submitting}>
          <Form.Item
            label={t("competitionGroups.name")}
            name="name"
            rules={[{ required: true, message: t("competitionGroups.nameRequired") }]}
          >
            <Input autoFocus placeholder={t("competitionGroups.namePlaceholder")} />
          </Form.Item>
          <Form.Item label={t("competitionGroups.gender")} name="gender">
            <Select
              allowClear
              placeholder={t("competitionGroups.genderPlaceholder")}
              options={[
                { label: t("competitionGroups.genderMale"), value: "male" },
                { label: t("competitionGroups.genderFemale"), value: "female" },
              ]}
            />
          </Form.Item>
          <Space wrap style={{ width: "100%" }}>
            <Form.Item label={t("competitionGroups.minYear")} name="minBirthYear">
              <InputNumber
                style={{ width: 180 }}
                precision={0}
                placeholder={t("competitionGroups.minYearPlaceholder")}
                min={0}
              />
            </Form.Item>
            <Form.Item label={t("competitionGroups.maxYear")} name="maxBirthYear">
              <InputNumber
                style={{ width: 180 }}
                precision={0}
                placeholder={t("competitionGroups.maxYearPlaceholder")}
                min={0}
              />
            </Form.Item>
            <Form.Item label={t("competitionGroups.price")} required>
              <Space.Compact>
                <Input style={{ width: 40, pointerEvents: "none", textAlign: "center" }} value="€" readOnly tabIndex={-1} />
                {/* the field itself, so that the form's value reaches the number input (it showed empty when editing) */}
                <Form.Item name="price" noStyle rules={[{ required: true, message: t("competitionGroups.priceRequired") }]}>
                  <InputNumber
                    style={{ width: 140 }}
                    precision={2}
                    min={0}
                    placeholder={t("competitionGroups.price")}
                  />
                </Form.Item>
              </Space.Compact>
            </Form.Item>
          </Space>
        </Form>
      </Modal>
    </Space>
  );
}
