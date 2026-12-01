import { access, readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import path from 'node:path';

// Test the exact static assets Cloudflare will serve, without starting the development host
// or a Worker runtime. Fail immediately when the site has not been built.
const root = path.resolve('.cloudflare/output/v1/workers/default/assets');
await access(path.join(root, 'docs/index.html'));

const types: Record<string, string> = {
	'.html': 'text/html; charset=utf-8',
	'.js': 'text/javascript',
	'.css': 'text/css',
	'.json': 'application/json',
	'.wasm': 'application/wasm',
	'.svg': 'image/svg+xml',
	'.png': 'image/png',
	'.webp': 'image/webp',
	'.woff2': 'font/woff2',
};

createServer(async (request, response) => {
	const url = new URL(request.url ?? '/', 'http://127.0.0.1');
	const pathname = decodeURIComponent(url.pathname);
	const file = path.resolve(root, `.${pathname}`, pathname.endsWith('/') ? 'index.html' : '');
	if (!file.startsWith(`${root}${path.sep}`)) {
		response.writeHead(403).end();
		return;
	}
	try {
		const body = await readFile(file);
		response.writeHead(200, {
			'content-type': types[path.extname(file)] ?? 'application/octet-stream',
		});
		response.end(body);
	} catch {
		response.writeHead(404).end();
	}
}).listen(4173, '127.0.0.1');
