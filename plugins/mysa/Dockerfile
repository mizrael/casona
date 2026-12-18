FROM node:26.15.1-trixie-slim@sha256:4c639e467eb49f2898bf18c790355d70dbc50d4b179af2370e202e30e57d96bf AS build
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

FROM gcr.io/distroless/nodejs26-debian13:nonroot@sha256:1999add58ac3e8267655ac284abb7a518edd4bc39c2d41fa77beb50844421661
WORKDIR /app
ENV NODE_ENV=production
COPY --from=build /app /app
USER 1001:1001
CMD ["mysa/dist/src/main.js"]
