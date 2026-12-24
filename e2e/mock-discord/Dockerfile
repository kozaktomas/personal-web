# Mock Discord webhook for the e2e stack (docker-compose.e2e.yml); server.mjs uses the Node stdlib only.
# node:26-alpine
FROM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33
WORKDIR /app
COPY server.mjs ./
# 1000:1000 = the image's `node` user (numeric, so the runtime can check it is not root)
USER 1000:1000
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 \
  CMD ["node", "-e", "fetch('http://127.0.0.1:3000/healthz').then(r => process.exit(r.ok ? 0 : 1), () => process.exit(1))"]
CMD ["node", "server.mjs"]
