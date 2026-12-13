// Mock Discord webhook for the e2e stack (docker-compose.e2e.yml). Node stdlib only, no dependencies.
//
//   POST   /webhook   record {received_at, body} and answer 204 like Discord does without ?wait=true
//   GET    /messages  JSON array of the recorded messages, oldest first
//   DELETE /messages  forget all recorded messages (204)
//   GET    /healthz   200 "ok"
//
// `body` is the parsed JSON payload, or the raw text when the request body is not valid JSON.
// The query string is ignored, so /webhook?wait=true is recorded too. PORT defaults to 3000.
import { createServer } from 'node:http';

const PORT = Number.parseInt(process.env.PORT ?? '3000', 10);
/** Request bodies above this size are rejected with 413 (Discord's own limit is far below it). */
const MAX_BODY_BYTES = 1024 * 1024;
/** Oldest messages are dropped beyond this count so a long test run cannot exhaust memory. */
const MAX_MESSAGES = 1000;

/** @type {{received_at: string, body: unknown}[]} */
let messages = [];

function send(res, status, body, contentType = 'application/json') {
  if (body === undefined) {
    res.writeHead(status).end();
    return;
  }
  const payload = typeof body === 'string' ? body : JSON.stringify(body);
  res.writeHead(status, { 'Content-Type': contentType, 'Cache-Control': 'no-store' }).end(payload);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        reject(Object.assign(new Error('body too large'), { status: 413 }));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

function parse(text) {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

const server = createServer(async (req, res) => {
  const path = new URL(req.url ?? '/', 'http://mock').pathname;
  const route = `${req.method} ${path}`;
  try {
    switch (route) {
      case 'POST /webhook': {
        const text = await readBody(req);
        messages.push({ received_at: new Date().toISOString(), body: parse(text) });
        if (messages.length > MAX_MESSAGES) messages = messages.slice(-MAX_MESSAGES);
        console.log(`recorded message #${messages.length} (${Buffer.byteLength(text)} bytes)`);
        send(res, 204);
        return;
      }
      case 'GET /messages':
        send(res, 200, messages);
        return;
      case 'DELETE /messages':
        messages = [];
        send(res, 204);
        return;
      case 'GET /healthz':
        send(res, 200, 'ok', 'text/plain; charset=utf-8');
        return;
      default:
        send(res, 404, { error: `no route for ${route}` });
    }
  } catch (err) {
    send(res, err.status ?? 500, { error: String(err.message ?? err) });
  }
});

server.listen(PORT, '0.0.0.0', () => console.log(`mock-discord listening on :${PORT}`));

// Exit promptly on `docker compose down` (PID 1 gets no default signal handlers).
for (const signal of ['SIGTERM', 'SIGINT']) {
  process.on(signal, () => server.close(() => process.exit(0)));
}
