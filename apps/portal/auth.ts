import NextAuth, { CredentialsSignin } from "next-auth";
import Credentials from "next-auth/providers/credentials";
import { db } from "@/lib/db";
import { checkLogin } from "@/lib/login";

// reaches the login form as `code`
class TooManyAttempts extends CredentialsSignin {
  code = "throttled";
}

export const { handlers, signIn, signOut, auth } = NextAuth({
  providers: [
    Credentials({
      credentials: {
        username: { label: "username", type: "text" },
        password: { label: "password", type: "password" },
      },
      authorize: async (credentials, request) => {
        const username = String(credentials?.username ?? "").trim();
        const password = String(credentials?.password ?? "");
        if (!username || !password) {
          return null;
        }

        // The last hop is the one our own reverse proxy added; without a proxy every caller shares one bucket.
        const address = request.headers.get("x-forwarded-for")?.split(",").at(-1)?.trim() || "unknown";
        const admin = await checkLogin(db, username, password, address);
        if (admin === "throttled") {
          throw new TooManyAttempts();
        }
        if (!admin) {
          return null;
        }

        return {
          id: admin.id,
          name: admin.displayName,
          email: `${admin.username}@local.portal`,
        };
      },
    }),
  ],
  session: { strategy: "jwt" },
  callbacks: {
    jwt({ token, user }) {
      if (user?.id) {
        token.sub = user.id;
      }
      return token;
    },
    session({ session, token }) {
      if (session.user && token.sub) {
        session.user.id = token.sub;
      }
      return session;
    },
  },
  pages: {
    signIn: "/",
  },
});
