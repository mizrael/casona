FROM node:24.24.0-trixie-slim@sha256:dba4ec110a0d6a2f5c030319586a231e634325e344b80577e25f9cbf303aa6f7 AS build
WORKDIR /app
COPY package.json package-lock.json tsconfig.base.json ./
COPY sdk-node/package.json sdk-node/
COPY mysa/package.json mysa/
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY sdk-node sdk-node
COPY mysa mysa
RUN npx tsc -b mysa \
 && npm prune --omit=dev --ignore-scripts --no-audit --no-fund \
 && rm -rf sdk-node/src sdk-node/test sdk-node/dist/test mysa/src mysa/test mysa/dist/test mysa/Dockerfile \
 && find node_modules/aws-crt/dist/bin -mindepth 1 -maxdepth 1 ! -name "linux-$(node -p process.arch)-glibc" -exec rm -rf {} + \
 && find . -name "*.tsbuildinfo" -delete

FROM gcr.io/distroless/nodejs24-debian13:nonroot@sha256:5fdb66b60fd1637afb585b529db7d4a3c58df77d6deecae93e6fb918844497fe
WORKDIR /app
ENV NODE_ENV=production
COPY --from=build /app /app
USER 1001:1001
CMD ["mysa/dist/src/main.js"]
