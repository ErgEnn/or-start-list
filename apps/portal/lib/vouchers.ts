import { and, asc, eq, isNull } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { events, registrations, vouchers } from "@/lib/db/schema";

export type VoucherHolder = {
  paymentGroupId: string;
  eolCode: string;
  /** vouchers no registration names */
  left: number;
  used: number;
  vouchers: {
    id: string;
    note: string | null;
    createdAt: Date;
    /** Empty = unused. More than one entry means several registrations name this voucher: show it to the admin. */
    usedBy: { eventId: string; eventName: string | null; eventDate: string | null }[];
  }[];
};

/**
 * Vouchers per payment group and competitor, with what used them. Nothing stores "used": a voucher
 * is used while a registration that is not cancelled names it (protocol.md 5.3). The tablet counts
 * the same way, so this is the only place the portal may decide whether a voucher is left.
 * Removed vouchers are not listed.
 */
export async function voucherUsage(
  db: Db,
  filter: { paymentGroupId?: string; eolCode?: string } = {},
): Promise<VoucherHolder[]> {
  const rows = await db
    .select({
      id: vouchers.id,
      paymentGroupId: vouchers.paymentGroupId,
      eolCode: vouchers.eolCode,
      note: vouchers.note,
      createdAt: vouchers.createdAt,
      eventId: registrations.eventId,
      eventName: events.name,
      eventDate: events.eventDate,
    })
    .from(vouchers)
    .leftJoin(registrations, and(eq(registrations.voucherId, vouchers.id), isNull(registrations.cancelledAt)))
    .leftJoin(events, eq(events.id, registrations.eventId))
    .where(
      and(
        isNull(vouchers.deletedAt),
        filter.paymentGroupId ? eq(vouchers.paymentGroupId, filter.paymentGroupId) : undefined,
        filter.eolCode ? eq(vouchers.eolCode, filter.eolCode) : undefined,
      ),
    )
    .orderBy(asc(vouchers.paymentGroupId), asc(vouchers.eolCode), asc(vouchers.createdAt), asc(vouchers.id));

  const holders: VoucherHolder[] = [];
  for (const row of rows) {
    let holder = holders.at(-1);
    if (holder?.paymentGroupId !== row.paymentGroupId || holder.eolCode !== row.eolCode) {
      holder = { paymentGroupId: row.paymentGroupId, eolCode: row.eolCode, left: 0, used: 0, vouchers: [] };
      holders.push(holder);
    }
    let voucher = holder.vouchers.at(-1);
    if (voucher?.id !== row.id) {
      voucher = { id: row.id, note: row.note, createdAt: row.createdAt, usedBy: [] };
      holder.vouchers.push(voucher);
      row.eventId ? holder.used++ : holder.left++;
    }
    if (row.eventId) {
      voucher.usedBy.push({ eventId: row.eventId, eventName: row.eventName, eventDate: row.eventDate });
    }
  }
  return holders;
}
