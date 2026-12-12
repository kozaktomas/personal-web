# Mock Discord webhook for the e2e stack (docker-compose.e2e.yml); server.mjs uses the Node stdlib only.
# node:24-alpine
FROM node:24-alpine@sha256:0b019592717d952c939500c73f855a8441f7b6d0b9ad4b4cdcaf086c7de477c4
WORKDIR /app
COPY server.mjs ./
# 1000:1000 = the image's `node` user (numeric, so the runtime can check it is not root)
USER 1000:1000
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 \
  CMD ["node", "-e", "fetch('http://127.0.0.1:3000/healthz').then(r => process.exit(r.ok ? 0 : 1), () => process.exit(1))"]
CMD ["node", "server.mjs"]
