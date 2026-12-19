"use client";

import { Button, Card, Input, Space, Statistic, Table, Tag, message } from "antd";
import Paragraph from "antd/es/typography/Paragraph";
import Title from "antd/es/typography/Title";
import { useEffect, useMemo, useState } from "react";
import { useCompetitorSearch } from "@/lib/hooks/use-competitor-search";
import { useT } from "@/lib/i18n-client";
import type { SourceCompetitorImportStatus } from "@/lib/source-competitors";

export default function CompetitorsPage() {
  const t = useT();
  const [paging, setPaging] = useState({ page: 1, pageSize: 25 });
  const { filteredRows, total, loading, refresh, searchInput, setSearchInput } = useCompetitorSearch({
    limit: paging.pageSize,
    offset: (paging.page - 1) * paging.pageSize,
  });
  const [isImporting, setIsImporting] = useState(false);
  const [lastImportedAt, setLastImportedAt] = useState<string | null>(null);
  const [messageApi, messageContextHolder] = message.useMessage();

  async function loadImportStatus() {
    const response = await fetch("/api/admin/competitors/import-source", {
      cache: "no-store",
    });
    if (!response.ok) {
      throw new Error(`Failed to load source import status (${response.status})`);
    }

    const payload = (await response.json()) as SourceCompetitorImportStatus;
    setLastImportedAt(payload.importedAt);
  }

  useEffect(() => {
    loadImportStatus().catch((error) => {
      console.error("Failed to load source competitor import status:", error);
      setLastImportedAt(null);
    });
  }, []);

  const formattedLastImportedAt = useMemo(() => {
    if (!lastImportedAt) {
      return t("competitors.lastSourceImportNever");
    }

    return new Date(lastImportedAt).toLocaleString();
  }, [lastImportedAt]);

  async function downloadFromOrigin() {
    setIsImporting(true);
    try {
      const response = await fetch("/api/admin/competitors/import-source", {
        method: "POST",
      });
      if (!response.ok) {
        throw new Error(`Import failed (${response.status})`);
      }
      const payload = (await response.json()) as { status: SourceCompetitorImportStatus };
      refresh();
      setLastImportedAt(payload.status.importedAt);
      messageApi.success(t("competitors.importSuccess"));
    } catch {
      messageApi.error(t("competitors.importError"));
    } finally {
      setIsImporting(false);
    }
  }

  return (
    <Space direction="vertical" size={16} style={{ width: "100%" }}>
      {messageContextHolder}
      <Card>
        <Space direction="vertical" style={{ width: "100%" }}>
          <Title level={3} style={{ margin: 0 }}>
            {t("competitors.title")}
          </Title>
          <Paragraph style={{ margin: 0, color: "#595959" }}>{t("competitors.subtitle")}</Paragraph>
          <Paragraph style={{ margin: 0, color: "#595959" }}>
            {t("competitors.lastSourceImport")}: {formattedLastImportedAt}
          </Paragraph>
          <Space>
            <Input
              value={searchInput}
              onChange={(event) => {
                setSearchInput(event.target.value);
                setPaging({ ...paging, page: 1 });
              }}
              placeholder={t("competitors.search")}
              style={{ width: 320 }}
            />
            <Button onClick={downloadFromOrigin} loading={isImporting}>
              {t("competitors.downloadOrigin")}
            </Button>
            <Button onClick={refresh}>{t("competitors.refresh")}</Button>
            <Statistic title={t("competitors.total")} value={total} style={{ display: "flex", gap: 8, alignItems: "baseline" }} />
          </Space>
        </Space>
      </Card>
      <Card>
        <Table
          loading={loading}
          rowKey={(row) => row.competitorId}
          dataSource={filteredRows}
          pagination={{
            current: paging.page,
            pageSize: paging.pageSize,
            total,
            onChange: (page, pageSize) => setPaging({ page, pageSize }),
          }}
          locale={{ emptyText: t("competitors.empty") }}
          scroll={{ x: 1200 }}
          columns={[
            {
              title: t("competitors.eolNumber"),
              key: "eolNumber",
              width: 140,
              render: (_, row) => (
                <Space>
                  {row.eolNumber}
                  {row.provisional ? <Tag color="blue">{t("competitors.addedAtDesk")}</Tag> : null}
                </Space>
              ),
            },
            { title: t("competitors.firstName"), dataIndex: "firstName", key: "firstName", width: 160 },
            { title: t("competitors.lastName"), dataIndex: "lastName", key: "lastName", width: 160 },
            {
              title: t("competitors.gender"),
              key: "gender",
              width: 130,
              render: (_, row) => (
                <Space>
                  {row.gender ? t(`competitors.gender.${row.gender}`) : null}
                  {row.genderCorrected ? <Tag color="orange">{t("competitors.corrected")}</Tag> : null}
                </Space>
              ),
            },
            {
              title: t("competitors.dob"),
              key: "dob",
              width: 130,
              render: (_, row) => (
                <Space>
                  {row.dob}
                  {row.dobCorrected ? <Tag color="orange">{t("competitors.corrected")}</Tag> : null}
                </Space>
              ),
            },
            { title: t("competitors.club"), dataIndex: "club", key: "club", width: 180 },
            { title: t("competitors.siCard"), dataIndex: "siCard", key: "siCard", width: 140 },
          ]}
        />
      </Card>
    </Space>
  );
}
