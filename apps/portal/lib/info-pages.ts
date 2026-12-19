import { and, asc, eq, isNull } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "@/lib/db";
import { infoPages } from "@/lib/db/schema";

// An info page is a Tiptap JSON document (protocol.md 5.2), never HTML. Tablets walk the tree with
// a native renderer, so the portal stores only what that renderer knows: the node and mark types
// below, which are what the editor offers (components/tiptap-templates/simple/simple-editor.tsx).
// Any other type is refused; attributes that are not listed are dropped.

type DocNode = { type: string; text?: string; attrs?: Record<string, unknown>; marks?: unknown[]; content?: DocNode[] };

const textAlign = z.enum(["left", "center", "right", "justify"]).nullish();

const mark = z.discriminatedUnion("type", [
  z.object({ type: z.enum(["bold", "italic", "strike", "underline"]) }),
  z.object({
    type: z.literal("link"),
    // the same rule as the editor's isAllowedUri: nothing a tablet could run, such as javascript:
    attrs: z.object({ href: z.string().max(2000).regex(/^(https?:\/\/|mailto:)/i) }),
  }),
  z.object({
    type: z.literal("highlight"),
    attrs: z.object({ color: z.string().regex(/^#[0-9a-f]{6}$/i).nullish() }).optional(),
  }),
]);

const content = z.lazy(() => z.array(node)).optional();

const node: z.ZodType<DocNode> = z.discriminatedUnion("type", [
  z.object({ type: z.literal("text"), text: z.string().min(1), marks: z.array(mark).optional() }),
  z.object({ type: z.enum(["hardBreak", "horizontalRule"]) }),
  z.object({ type: z.literal("paragraph"), attrs: z.object({ textAlign }).optional(), content }),
  z.object({ type: z.literal("heading"), attrs: z.object({ level: z.number().int().min(1).max(4), textAlign }), content }),
  z.object({ type: z.enum(["bulletList", "listItem", "blockquote"]), content }),
  z.object({ type: z.literal("orderedList"), attrs: z.object({ start: z.number().int().min(0) }).optional(), content }),
]);

// at least one block, as the editor's own schema demands: it cannot open a document with none
export const infoPageDocSchema = z.object({ type: z.literal("doc"), content: z.array(node).min(1) });

/** An info page as the admin API receives it. */
export const infoPageSchema = z.object({
  title: z.string().trim().min(1).max(200),
  doc: infoPageDocSchema,
  sortOrder: z.number().int().min(0).max(9999),
});

export type InfoPageInput = z.infer<typeof infoPageSchema>;

// Writes below change a table that tablets download: call them inside writeTx (lib/db.ts).

const live = (id: string) => and(eq(infoPages.id, id), isNull(infoPages.deletedAt));

/** In the order tablets show them. */
export function listInfoPages(db: Db) {
  return db
    .select({
      id: infoPages.id,
      title: infoPages.title,
      doc: infoPages.doc,
      sortOrder: infoPages.sortOrder,
      updatedAt: infoPages.updatedAt,
    })
    .from(infoPages)
    .where(isNull(infoPages.deletedAt))
    .orderBy(asc(infoPages.sortOrder), asc(infoPages.title));
}

export async function createInfoPage(db: Db, values: InfoPageInput) {
  const [page] = await db.insert(infoPages).values(values).returning({ id: infoPages.id });
  return page;
}

/** False when there is no such page. */
export async function updateInfoPage(db: Db, id: string, values: InfoPageInput) {
  const updated = await db.update(infoPages).set(values).where(live(id)).returning({ id: infoPages.id });
  return updated.length > 0;
}

/** Soft delete. False when there is no such page. */
export async function deleteInfoPage(db: Db, id: string) {
  const deleted = await db.update(infoPages).set({ deletedAt: new Date() }).where(live(id)).returning({ id: infoPages.id });
  return deleted.length > 0;
}
