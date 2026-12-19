import { getSchema } from "@tiptap/core";
import { NextRequest } from "next/server";
import { beforeEach, expect, it, vi } from "vitest";
import { PUT as putRoute } from "@/app/api/admin/info-pages/[id]/route";
import { POST as postRoute } from "@/app/api/admin/info-pages/route";
import { auth } from "@/auth";
import { extensions } from "@/components/tiptap-templates/simple/extensions";
import { db, writeTx } from "@/lib/db";
import { infoPages } from "@/lib/db/schema";
import { createInfoPage, deleteInfoPage, infoPageDocSchema, infoPageSchema, listInfoPages, updateInfoPage } from "@/lib/info-pages";
import { resetData } from "./harness";

beforeEach(resetData);

const text = (value: string, marks?: unknown[]) => ({ type: "text", text: value, ...(marks ? { marks } : {}) });
const doc = (...content: unknown[]) => ({ type: "doc", content });
const paragraph = (...content: unknown[]) => ({ type: "paragraph", attrs: { textAlign: null }, content });

// everything the editor can produce (research/08-portal.md section 6, after the trim)
const everything = doc(
  { type: "heading", attrs: { level: 4, textAlign: "center" }, content: [text("Parkimine")] },
  paragraph(
    text("Paks", [{ type: "bold" }, { type: "italic" }, { type: "strike" }, { type: "underline" }]),
    { type: "hardBreak" },
    text("kaart", [{ type: "link", attrs: { href: "https://example.ee/kaart" } }]),
    text("kiri", [{ type: "link", attrs: { href: "mailto:info@example.ee" } }]),
    text("tähtis", [{ type: "highlight", attrs: { color: "#fef9c3" } }]),
  ),
  { type: "bulletList", content: [{ type: "listItem", content: [paragraph(text("üks"))] }] },
  {
    type: "orderedList",
    attrs: { start: 3 },
    content: [{ type: "listItem", content: [paragraph(text("kolm")), { type: "bulletList", content: [{ type: "listItem", content: [paragraph()] }] }] }],
  },
  { type: "blockquote", content: [paragraph(text("tsitaat"))] },
  { type: "horizontalRule" },
  { type: "paragraph" },
);

it("knows exactly the node and mark types of the editor", () => {
  const editor = getSchema(extensions);
  const used = { nodes: new Set<string>(), marks: new Set<string>() };
  const walk = (node: { type: string; marks?: { type: string }[]; content?: unknown[] }) => {
    used.nodes.add(node.type);
    node.marks?.forEach((mark) => used.marks.add(mark.type));
    node.content?.forEach((child) => walk(child as typeof node));
  };
  walk(everything);
  // a type added to the editor must be added to `everything`, and so to the validator
  expect([...used.nodes].sort()).toEqual(Object.keys(editor.nodes).sort());
  expect([...used.marks].sort()).toEqual(Object.keys(editor.marks).sort());

  // the editor's own JSON passes, and what is stored loads back as the same document
  const fromEditor = editor.nodeFromJSON(everything);
  fromEditor.check();
  const stored = infoPageDocSchema.parse(fromEditor.toJSON());
  expect(editor.nodeFromJSON(stored).toJSON()).toEqual(fromEditor.toJSON());
});

it("accepts what the editor produces and drops attributes it does not know", () => {
  expect(infoPageDocSchema.parse(everything)).toEqual(everything);

  const link = { href: "http://example.ee", target: "_blank", rel: "noopener", class: "x", title: null };
  const parsed = infoPageDocSchema.parse(
    doc({ type: "orderedList", attrs: { start: 1, type: "a" }, content: [], onclick: "x" }, paragraph(text("a", [{ type: "link", attrs: link }]))),
  );
  expect(parsed).toEqual(
    doc({ type: "orderedList", attrs: { start: 1 }, content: [] }, paragraph(text("a", [{ type: "link", attrs: { href: "http://example.ee" } }]))),
  );
});

it("refuses unknown nodes and marks, wherever they are, and links that are not http, https or mailto", () => {
  const bad = [
    doc({ type: "codeBlock", attrs: { language: "js" }, content: [text("x")] }),
    doc({ type: "image", attrs: { src: "https://example.ee/a.png" } }),
    doc({ type: "taskList", content: [] }),
    doc({ type: "blockquote", content: [{ type: "bulletList", content: [{ type: "listItem", content: [{ type: "iframe" }] }] }] }),
    doc(paragraph(text("x", [{ type: "code" }]))),
    doc(paragraph(text("x", [{ type: "superscript" }]))),
    doc(paragraph(text("x", [{ type: "link", attrs: { href: "javascript:alert(1)" } }]))),
    doc(paragraph(text("x", [{ type: "link", attrs: { href: " JavaScript:alert(1)" } }]))),
    doc(paragraph(text("x", [{ type: "link", attrs: { href: "/dashboard" } }]))),
    doc(paragraph(text("x", [{ type: "link", attrs: {} }]))),
    doc(paragraph(text("x", [{ type: "highlight", attrs: { color: "var(--tt-color-highlight-yellow)" } }]))),
    doc({ type: "heading", attrs: { level: 5 }, content: [text("x")] }),
    doc({ type: "paragraph", attrs: { textAlign: "middle" } }),
    doc(paragraph(text(""))),
    doc(),
    { type: "paragraph" },
    "<p>html</p>",
    null,
  ];
  for (const value of bad) {
    expect(infoPageDocSchema.safeParse(value).success, JSON.stringify(value)).toBe(false);
  }
});

it("keeps pages in their order and soft-deletes", async () => {
  const page = (title: string, sortOrder: number) => infoPageSchema.parse({ title, sortOrder, doc: doc(paragraph(text(title))) });
  const [b, a] = await writeTx(async (tx) => [await createInfoPage(tx, page("Buss", 2)), await createInfoPage(tx, page("Ajakava", 1))]);
  expect((await listInfoPages(db)).map((row) => [row.title, row.sortOrder])).toEqual([
    ["Ajakava", 1],
    ["Buss", 2],
  ]);

  expect(await writeTx((tx) => updateInfoPage(tx, b.id, page("Buss", 0)))).toBe(true);
  expect((await listInfoPages(db)).map((row) => row.title)).toEqual(["Buss", "Ajakava"]);
  expect((await listInfoPages(db))[0].doc).toEqual(doc(paragraph(text("Buss"))));

  expect(await writeTx((tx) => deleteInfoPage(tx, a.id))).toBe(true);
  expect(await writeTx((tx) => deleteInfoPage(tx, a.id))).toBe(false);
  expect(await writeTx((tx) => updateInfoPage(tx, a.id, page("Ajakava", 5)))).toBe(false);
  expect((await listInfoPages(db)).map((row) => row.title)).toEqual(["Buss"]);
  expect(await db.select().from(infoPages)).toHaveLength(2);
});

it("info page routes store the validated document and answer 400 to a bad one", async () => {
  vi.mocked(auth).mockResolvedValue({ user: { id: "admin-1" }, expires: "" } as never);
  const request = (body: unknown) => new NextRequest("http://portal/api/admin/info-pages", { method: "POST", body: JSON.stringify(body) });
  const noParams = { params: Promise.resolve({}) };
  const script = doc(paragraph(text("x", [{ type: "link", attrs: { href: "javascript:alert(1)" } }])));

  const created = await postRoute(request({ title: " Info ", sortOrder: 0, doc: doc({ type: "paragraph", style: "color:red" }) }), noParams);
  expect(created.status).toBe(201);
  const { id } = await created.json();
  expect(await listInfoPages(db)).toMatchObject([{ id, title: "Info", doc: doc({ type: "paragraph" }) }]);

  expect((await postRoute(request({ title: "Info", sortOrder: 0, doc: script }), noParams)).status).toBe(400);
  expect((await postRoute(request({ title: "Info", sortOrder: 0, content: "<p>html</p>" }), noParams)).status).toBe(400);
  expect((await putRoute(request({ title: "Info", sortOrder: 0, doc: script }), { params: Promise.resolve({ id }) })).status).toBe(400);
  expect((await putRoute(request({ title: "Info", sortOrder: 0, doc: doc(paragraph()) }), { params: Promise.resolve({ id: "17" }) })).status).toBe(404);
  expect(await listInfoPages(db)).toHaveLength(1);
  vi.mocked(auth).mockResolvedValue(null as never);
});
