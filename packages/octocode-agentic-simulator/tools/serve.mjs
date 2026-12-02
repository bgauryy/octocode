import http from 'node:http';
import { readFile } from 'node:fs/promises';
const port = Number(process.env.PORT ?? 4178);
if (!Number.isInteger(port) || port < 0 || port > 65535)
  throw new Error('Invalid PORT');
const file = new URL('../dist/index.html', import.meta.url);
const content = await readFile(file);
const server = http.createServer((request, response) => {
  if (request.method !== 'GET' || !['/', '/index.html'].includes(request.url)) {
    response.writeHead(404);
    response.end('Not found');
    return;
  }
  response.writeHead(200, {
    'Content-Type': 'text/html; charset=utf-8',
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  response.end(content);
});
server.listen(port, '127.0.0.1', () => {
  const address = server.address();
  process.stdout.write(
    `Agentic Simulator: http://127.0.0.1:${typeof address === 'object' ? address.port : port}\n`
  );
});
for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => server.close());
