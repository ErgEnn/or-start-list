// Money is integer cents everywhere: database, admin API, sync protocol.
// Euros exist only at the edge of a form or a table cell.

/** A euro amount from a form (12.5, "12.50") as cents. Negative, non-numeric or sub-cent input is "invalid". */
export function eurosToCents(value: unknown): number | "invalid" {
  const euros = typeof value === "string" && value.trim() ? Number(value.trim()) : value;
  if (typeof euros !== "number" || !Number.isFinite(euros) || euros < 0) {
    return "invalid";
  }
  const cents = Math.round(euros * 100);
  return Math.abs(euros * 100 - cents) > 1e-6 ? "invalid" : cents;
}

/** As eurosToCents, but an empty field is null. */
export function optionalEurosToCents(value: unknown): number | null | "invalid" {
  if (value === null || value === undefined || value === "") {
    return null;
  }
  return eurosToCents(value);
}

/** For a form field's initial value. */
export function centsToEuros(cents: number): number {
  return cents / 100;
}

export function formatCents(cents: number | null | undefined): string {
  if (cents === null || cents === undefined) {
    return "-";
  }
  return `\u20ac${(cents / 100).toFixed(2)}`;
}
