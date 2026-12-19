import { and, asc, count, countDistinct, desc, eq, inArray, isNotNull, isNull, sql } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { competitors, events, paymentGroupMembers, paymentGroups, registrations, vouchers } from "@/lib/db/schema";
import { eurosToCents } from "@/lib/money";
import { voucherUsage, type VoucherHolder } from "@/lib/vouchers";

// Payment groups, their members and their vouchers (design.md 3.8). Writes take a writeTx transaction.

/** The most vouchers one request or one import line may give a competitor. */
export const MAX_VOUCHERS_AT_ONCE = 100;

export type GroupInput = {
  name: string;
  colorHex: string | null;
  priceOverrideCents: number | null;
  autoFromRegistrations: boolean;
  usesVouchers: boolean;
  sortOrder: number;
};

export const isCents = (value: unknown): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 0;

/** A create or update request body as a group, or null when it is not valid. */
export function parseGroupInput(body: Record<string, unknown> | null): GroupInput | null {
  const name = typeof body?.name === "string" ? body.name.trim() : "";
  const color = body?.colorHex ?? "";
  const price = body?.priceOverrideCents ?? null;
  const autoFromRegistrations = body?.autoFromRegistrations === true;
  if (!name || typeof color !== "string" || !/^(#[0-9A-Fa-f]{6})?$/.test(color.trim()) || (price !== null && !isCents(price))) {
    return null;
  }
  return {
    name,
    colorHex: color.trim().toUpperCase() || null,
    // an auto group changes no price and holds no vouchers
    priceOverrideCents: autoFromRegistrations ? null : price,
    autoFromRegistrations,
    usesVouchers: !autoFromRegistrations && body?.usesVouchers === true,
    sortOrder: typeof body?.sortOrder === "number" && Number.isInteger(body.sortOrder) ? body.sortOrder : 0,
  };
}

const groupColumns = {
  paymentGroupId: paymentGroups.id,
  name: paymentGroups.name,
  colorHex: paymentGroups.colorHex,
  priceOverrideCents: paymentGroups.priceOverrideCents,
  autoFromRegistrations: paymentGroups.autoFromRegistrations,
  usesVouchers: paymentGroups.usesVouchers,
  sortOrder: paymentGroups.sortOrder,
};

const liveGroup = (paymentGroupId: string) => and(eq(paymentGroups.id, paymentGroupId), isNull(paymentGroups.deletedAt));

const membersOf = (paymentGroupId: string) =>
  and(eq(paymentGroupMembers.paymentGroupId, paymentGroupId), isNull(paymentGroupMembers.deletedAt));

// An auto group has no member rows: it is everyone with a registration.
async function registeredCount(db: Db) {
  const [row] = await db
    .select({ count: countDistinct(registrations.eolCode) })
    .from(registrations)
    .where(isNull(registrations.cancelledAt));
  return row.count;
}

export async function listGroups(db: Db) {
  const groups = await db
    .select({ ...groupColumns, competitorsCount: count(paymentGroupMembers.eolCode) })
    .from(paymentGroups)
    .leftJoin(
      paymentGroupMembers,
      and(eq(paymentGroupMembers.paymentGroupId, paymentGroups.id), isNull(paymentGroupMembers.deletedAt)),
    )
    .where(isNull(paymentGroups.deletedAt))
    .groupBy(paymentGroups.id)
    .orderBy(desc(paymentGroups.sortOrder), asc(paymentGroups.name), asc(paymentGroups.id));
  const registered = groups.some((group) => group.autoFromRegistrations) ? await registeredCount(db) : 0;
  return groups.map((group) => (group.autoFromRegistrations ? { ...group, competitorsCount: registered } : group));
}

/** The group with its members, their vouchers and what an admin has to settle. Null when there is no such group. */
export async function getGroup(db: Db, paymentGroupId: string) {
  const [group] = await db.select(groupColumns).from(paymentGroups).where(liveGroup(paymentGroupId));
  if (!group) {
    return null;
  }
  if (group.autoFromRegistrations) {
    return { ...group, competitorsCount: await registeredCount(db), competitors: [], toSettle: [] };
  }

  const members = await db
    .select({
      eolCode: paymentGroupMembers.eolCode,
      priceOverrideCents: paymentGroupMembers.priceOverrideCents,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      club: competitors.club,
    })
    .from(paymentGroupMembers)
    .leftJoin(competitors, eq(competitors.eolCode, paymentGroupMembers.eolCode))
    .where(membersOf(paymentGroupId))
    .orderBy(asc(competitors.lastName), asc(competitors.firstName), asc(paymentGroupMembers.eolCode));
  const usage = group.usesVouchers ? await voucherUsage(db, { paymentGroupId }) : [];
  const held = new Map(usage.map((holder) => [holder.eolCode, holder]));

  return {
    ...group,
    competitorsCount: members.length,
    competitors: members.map((member) => ({
      ...member,
      vouchersLeft: held.get(member.eolCode)?.left ?? 0,
      vouchersUsed: held.get(member.eolCode)?.used ?? 0,
      vouchers: held.get(member.eolCode)?.vouchers ?? [],
    })),
    toSettle: group.usesVouchers ? await toSettle(db, paymentGroupId, usage) : [],
  };
}

/**
 * Registrations this group paid for that do not hold a voucher of their own: none was named (staff
 * took the competitor's word at the desk), the one named is removed or unknown, or another
 * registration names it too. `usage` is voucherUsage() of the group.
 */
async function toSettle(db: Db, paymentGroupId: string, usage: VoucherHolder[]) {
  const namedBy = new Map(usage.flatMap((holder) => holder.vouchers.map((voucher) => [voucher.id, voucher.usedBy.length] as const)));
  // shortcut: reads every registration the group ever paid for and filters here, move the filter into SQL if a group passes ~10 000
  const paid = await db
    .select({
      eventId: registrations.eventId,
      eventName: events.name,
      eventDate: events.eventDate,
      eolCode: registrations.eolCode,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      voucherId: registrations.voucherId,
    })
    .from(registrations)
    .leftJoin(events, eq(events.id, registrations.eventId))
    .leftJoin(competitors, eq(competitors.eolCode, registrations.eolCode))
    .where(and(eq(registrations.paymentGroupId, paymentGroupId), isNull(registrations.cancelledAt)))
    .orderBy(asc(events.eventDate), asc(competitors.lastName), asc(competitors.firstName), asc(registrations.eolCode));

  return paid.flatMap(({ voucherId, ...registration }) => {
    const problem = !voucherId
      ? ("noVoucher" as const)
      : !namedBy.has(voucherId)
        ? ("unknownVoucher" as const)
        : namedBy.get(voucherId)! > 1
          ? ("sharedVoucher" as const)
          : null;
    return problem ? [{ ...registration, problem }] : [];
  });
}

export async function createGroup(tx: Db, input: GroupInput) {
  const [group] = await tx.insert(paymentGroups).values(input).returning({ id: paymentGroups.id });
  return group.id;
}

/** Returns false when there is no such group. */
export async function updateGroup(tx: Db, paymentGroupId: string, input: GroupInput) {
  const updated = await tx.update(paymentGroups).set(input).where(liveGroup(paymentGroupId)).returning({ id: paymentGroups.id });
  if (updated.length > 0 && input.autoFromRegistrations) {
    await removeMembers(tx, paymentGroupId);
  }
  return updated.length > 0;
}

/** Removes the group, its members and its unused vouchers. Returns false when there is no such group. */
export async function deleteGroup(tx: Db, paymentGroupId: string) {
  const deleted = await tx
    .update(paymentGroups)
    .set({ deletedAt: new Date() })
    .where(liveGroup(paymentGroupId))
    .returning({ id: paymentGroups.id });
  if (deleted.length > 0) {
    await removeMembers(tx, paymentGroupId);
  }
  return deleted.length > 0;
}

/**
 * Removes the group's members (all, or `only` these) and their unused vouchers. Used vouchers stay
 * as history. Returns how many members were removed.
 */
export async function removeMembers(tx: Db, paymentGroupId: string, only?: string[]) {
  if (only?.length === 0) {
    return 0;
  }
  const removed = await tx
    .update(paymentGroupMembers)
    .set({ deletedAt: new Date() })
    .where(and(membersOf(paymentGroupId), only && inArray(paymentGroupMembers.eolCode, only)))
    .returning({ eolCode: paymentGroupMembers.eolCode });
  const unused = (await voucherUsage(tx, { paymentGroupId }))
    .filter((holder) => !only || only.includes(holder.eolCode))
    .flatMap((holder) => holder.vouchers.filter((voucher) => voucher.usedBy.length === 0).map((voucher) => voucher.id));
  if (unused.length > 0) {
    await tx.update(vouchers).set({ deletedAt: new Date() }).where(inArray(vouchers.id, unused));
  }
  return removed.length;
}

// A removed member comes back without a price of their own, as when a desk adds them; a current
// member is left alone.
async function addMembers(tx: Db, paymentGroupId: string, eolCodes: string[]) {
  await tx
    .insert(paymentGroupMembers)
    .values(eolCodes.map((eolCode) => ({ paymentGroupId, eolCode })))
    .onConflictDoUpdate({
      target: [paymentGroupMembers.paymentGroupId, paymentGroupMembers.eolCode],
      set: { deletedAt: null, priceOverrideCents: null },
      setWhere: isNotNull(paymentGroupMembers.deletedAt),
    });
}

/** Returns false when there is no such group, or it is an auto group. */
export async function addMember(tx: Db, paymentGroupId: string, eolCode: string) {
  const [group] = await tx.select({ auto: paymentGroups.autoFromRegistrations }).from(paymentGroups).where(liveGroup(paymentGroupId));
  if (!group || group.auto) {
    return false;
  }
  await addMembers(tx, paymentGroupId, [eolCode]);
  return true;
}

/** Returns false when the competitor is not a member. */
export async function setMemberPrice(tx: Db, paymentGroupId: string, eolCode: string, priceOverrideCents: number | null) {
  const updated = await tx
    .update(paymentGroupMembers)
    .set({ priceOverrideCents })
    .where(and(membersOf(paymentGroupId), eq(paymentGroupMembers.eolCode, eolCode)))
    .returning({ eolCode: paymentGroupMembers.eolCode });
  return updated.length > 0;
}

/**
 * Gives the competitor `count` vouchers and returns their ids. A competitor who is not yet listed
 * becomes a member. Null when the group is missing or does not work with vouchers.
 */
export async function giveVouchers(
  tx: Db,
  paymentGroupId: string,
  eolCode: string,
  count: number,
  note: string | null,
  adminId: string | null,
) {
  const [group] = await tx.select({ usesVouchers: paymentGroups.usesVouchers }).from(paymentGroups).where(liveGroup(paymentGroupId));
  if (!group?.usesVouchers) {
    return null;
  }
  await addMembers(tx, paymentGroupId, [eolCode]);
  const given = await tx
    .insert(vouchers)
    .values(Array.from({ length: count }, () => ({ paymentGroupId, eolCode, note, createdBy: adminId })))
    .returning({ id: vouchers.id });
  return given.map((voucher) => voucher.id);
}

/** Removes the competitor's newest unused voucher. Returns false when they have none: a used voucher is never removed. */
export async function removeUnusedVoucher(tx: Db, paymentGroupId: string, eolCode: string) {
  const [holder] = await voucherUsage(tx, { paymentGroupId, eolCode });
  const unused = holder?.vouchers.filter((voucher) => voucher.usedBy.length === 0).at(-1);
  if (!unused) {
    return false;
  }
  await tx.update(vouchers).set({ deletedAt: new Date() }).where(eq(vouchers.id, unused.id));
  return true;
}

/**
 * Settles one row of the to-settle list: gives the competitor a voucher and names it on their
 * registration at that event. Returns false when that registration has nothing to settle.
 */
export async function attachVoucher(tx: Db, paymentGroupId: string, eolCode: string, eventId: string, adminId: string | null) {
  const open = await toSettle(tx, paymentGroupId, await voucherUsage(tx, { paymentGroupId }));
  if (!open.some((registration) => registration.eventId === eventId && registration.eolCode === eolCode)) {
    return false;
  }
  const given = await giveVouchers(tx, paymentGroupId, eolCode, 1, null, adminId);
  if (!given) {
    return false;
  }
  // the one place the portal writes a registration: the new revision carries the voucher to the tablets
  await tx
    .update(registrations)
    .set({ voucherId: given[0] })
    .where(and(eq(registrations.eventId, eventId), eq(registrations.eolCode, eolCode)));
  return true;
}

/** Of these EOL codes, the ones the directory does not have. */
export async function unknownEolCodes(db: Db, eolCodes: string[]) {
  const known = await db
    .select({ eolCode: competitors.eolCode })
    .from(competitors)
    .where(and(inArray(competitors.eolCode, eolCodes), isNull(competitors.deletedAt)));
  const found = new Set(known.map((competitor) => competitor.eolCode));
  return eolCodes.filter((eolCode) => !found.has(eolCode));
}

// One competitor per line: EOL code, then optionally the number of vouchers to give (a group that
// works with vouchers) or the member's own price in euros (any other group). Null = not valid.
function parseMembersCsv(text: string, usesVouchers: boolean) {
  const rows = new Map<string, { eolCode: string; priceOverrideCents: number | null; vouchers: number }>();
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) {
      continue;
    }
    const [eolCode, second = ""] = line.split(/[,;]/).map((part) => part.trim());
    const vouchers = usesVouchers ? Number(second) : 0;
    const priceOverrideCents = usesVouchers || !second ? null : eurosToCents(second);
    if (!eolCode || !Number.isInteger(vouchers) || vouchers < 0 || vouchers > MAX_VOUCHERS_AT_ONCE || priceOverrideCents === "invalid") {
      return null;
    }
    if (!rows.has(eolCode)) {
      rows.set(eolCode, { eolCode, priceOverrideCents, vouchers });
    }
  }
  return [...rows.values()];
}

/**
 * Makes the file the group's member list. Applied as a difference: a member the file keeps
 * unchanged is not written, so tablets are sent only what changed. Members the file leaves out are
 * removed. Vouchers in the file are given on top of what the competitor has.
 */
export async function importMembers(tx: Db, paymentGroupId: string, csv: string, note: string | null, adminId: string | null) {
  const [group] = await tx
    .select({ usesVouchers: paymentGroups.usesVouchers, auto: paymentGroups.autoFromRegistrations })
    .from(paymentGroups)
    .where(liveGroup(paymentGroupId));
  if (!group || group.auto) {
    return { error: "not_found" as const };
  }
  const rows = parseMembersCsv(csv, group.usesVouchers);
  if (!rows || rows.length === 0) {
    return { error: "invalid_csv" as const };
  }
  const eolCodes = rows.map((row) => row.eolCode);
  const notFound = await unknownEolCodes(tx, eolCodes);
  if (notFound.length > 0) {
    return { error: "unknown_eol" as const, notFound };
  }

  const current = await tx.select({ eolCode: paymentGroupMembers.eolCode }).from(paymentGroupMembers).where(membersOf(paymentGroupId));
  await removeMembers(
    tx,
    paymentGroupId,
    current.map((member) => member.eolCode).filter((eolCode) => !eolCodes.includes(eolCode)),
  );

  if (!group.usesVouchers) {
    // the trigger ignores an update that changes nothing, so only real differences reach tablets
    await tx
      .insert(paymentGroupMembers)
      .values(rows.map(({ eolCode, priceOverrideCents }) => ({ paymentGroupId, eolCode, priceOverrideCents })))
      .onConflictDoUpdate({
        target: [paymentGroupMembers.paymentGroupId, paymentGroupMembers.eolCode],
        set: { deletedAt: null, priceOverrideCents: sql`excluded.price_override_cents` },
      });
    return { imported: rows.length, vouchersGiven: 0 };
  }

  await addMembers(tx, paymentGroupId, eolCodes);
  const given = rows.flatMap((row) =>
    Array.from({ length: row.vouchers }, () => ({ paymentGroupId, eolCode: row.eolCode, note, createdBy: adminId })),
  );
  if (given.length > 0) {
    await tx.insert(vouchers).values(given);
  }
  return { imported: rows.length, vouchersGiven: given.length };
}
