import { NextRequest, NextResponse } from "next/server";
import { auth } from "@/auth";

export async function requireAdminSession() {
  const session = await auth();
  if (!session?.user?.id) {
    return NextResponse.json({ error: "Unauthorized" }, { status: 401 });
  }
  return null;
}

/**
 * Wraps a handler under app/api/admin: answers 401 without an admin session, otherwise calls the
 * handler with the route params already awaited and the admin's id.
 */
export function adminRoute<P = Record<string, never>>(
  handler: (request: NextRequest, context: { params: P; adminId: string }) => Promise<Response> | Response,
) {
  return async (request: NextRequest, context: { params: Promise<P> }): Promise<Response> => {
    const session = await auth();
    const adminId = session?.user?.id;
    if (!adminId) {
      return NextResponse.json({ error: "Unauthorized" }, { status: 401 });
    }
    return handler(request, { params: await context.params, adminId });
  };
}
