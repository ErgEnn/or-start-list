FROM node:24-alpine AS base
ENV PNPM_HOME="/pnpm"
ENV PATH="$PNPM_HOME:$PATH"
RUN corepack enable

FROM base AS deps
WORKDIR /app
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/portal/package.json apps/portal/package.json
RUN pnpm install --frozen-lockfile

FROM deps AS builder
WORKDIR /app
COPY . .
RUN pnpm --filter @or/portal build

FROM node:24-alpine AS runner
WORKDIR /app
ENV NODE_ENV=production
ENV PORT=3000
ENV HOSTNAME=0.0.0.0

# owned by the user the server runs as: Next writes its cache under .next
COPY --from=builder --chown=node:node /app/apps/portal/.next/standalone ./
COPY --from=builder --chown=node:node /app/apps/portal/.next/static ./apps/portal/.next/static
# The SQL migrations are read from disk at start-up; Next's standalone output does not include them.
COPY --from=builder --chown=node:node /app/apps/portal/drizzle ./apps/portal/drizzle
ENV MIGRATIONS_DIR=/app/apps/portal/drizzle

USER node
EXPOSE 3000

CMD ["node", "apps/portal/server.js"]
