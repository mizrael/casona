FROM node:26.15.0-trixie-slim@sha256:d1bc497dd8ceb2b022365a924f667bca16d1cfe64079911ede70f426a8346818 AS build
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

FROM gcr.io/distroless/nodejs26-debian13:nonroot@sha256:98f3e55809fbef854a14bbcfc7a83e70906ff818643b60ff1c997a1c9ff49ac9
WORKDIR /app
ENV NODE_ENV=production
COPY --from=build /app /app
USER 1001:1001
CMD ["mysa/dist/src/main.js"]
