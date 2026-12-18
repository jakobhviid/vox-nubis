# The browser peer's image: Debian's Chromium and puppeteer-core. The script itself, peer.mjs, is mounted from
# /opt/nc/browser-peer at run time (run.sh), so a change to it needs no new image.
FROM node:24-trixie-slim
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends chromium fonts-dejavu-core ca-certificates \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /peer
RUN npm install --no-audit --no-fund --loglevel=error puppeteer-core@26
ENTRYPOINT ["node", "/peer/app/peer.mjs"]
