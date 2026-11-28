# Setup script and end-to-end tests. Chromium comes with the image; Node runs the .ts files directly.
FROM mcr.microsoft.com/playwright:v1.65.1-noble
WORKDIR /t
COPY tests/package.json tests/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY tests/*.ts ./
# Read by the fitness check in flows.test.ts (messaging must not read login identifiers).
COPY tx/src ./tx-src
CMD ["node", "--test", "--test-concurrency=1", "flows.test.ts"]
