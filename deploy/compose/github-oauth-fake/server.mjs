import { createHash, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';

const port = 8080;
const clientId = required('LINEX_FAKE_GITHUB_CLIENT_ID');
const callbackUrl = required('LINEX_FAKE_GITHUB_CALLBACK_URL');
const clientSecret = readFileSync(required('LINEX_FAKE_GITHUB_CLIENT_SECRET_FILE'), 'utf8').trim();
const requiredScope = 'read:user user:email';
const reportedScope = 'read:user,user:email';
const codes = new Map();
const tokens = new Set();

function required(name) {
  const value = process.env[name];
  if (!value) throw new Error(`missing ${name}`);
  return value;
}

function json(response, status, value, headers = {}) {
  const body = JSON.stringify(value);
  response.writeHead(status, {
    'cache-control': 'no-store',
    'content-length': Buffer.byteLength(body),
    'content-type': 'application/json',
    ...headers,
  });
  response.end(body);
}

function reject(response) {
  json(response, 400, { error: 'invalid_request' });
}

function base64url(bytes) {
  return Buffer.from(bytes).toString('base64url');
}

function bearerToken(request) {
  const value = request.headers.authorization;
  return typeof value === 'string' && value.startsWith('Bearer ') ? value.slice(7) : undefined;
}

function authorized(request) {
  const token = bearerToken(request);
  return token !== undefined && tokens.has(token);
}

function providerHeaders() {
  return { 'x-oauth-scopes': 'read:user, user:email' };
}

async function readBody(request) {
  const chunks = [];
  let length = 0;
  for await (const chunk of request) {
    length += chunk.length;
    if (length > 16 * 1024) throw new Error('oversized');
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString('utf8');
}

async function handle(request, response) {
  if (!request.url || request.url.length > 8192) return reject(response);
  const url = new URL(request.url, 'http://github-oauth-fake.invalid');

  if (request.method === 'GET' && url.pathname === '/health') {
    return json(response, 200, {
      service: 'github-oauth',
      scope: 'behavioral-test-only',
      providerContractConformance: false,
      implementationComplete: false,
    });
  }

  if (request.method === 'GET' && url.pathname === '/authorize') {
    const names = [...url.searchParams.keys()];
    if (
      names.length !== 6 ||
      new Set(names).size !== 6 ||
      url.searchParams.get('client_id') !== clientId ||
      url.searchParams.get('redirect_uri') !== callbackUrl ||
      url.searchParams.get('scope') !== requiredScope ||
      url.searchParams.get('code_challenge_method') !== 'S256'
    ) {
      return reject(response);
    }
    const state = url.searchParams.get('state');
    const challenge = url.searchParams.get('code_challenge');
    if (!state || !challenge) return reject(response);
    const code = base64url(randomBytes(32));
    codes.set(code, { challenge, redirectUri: callbackUrl });
    const target = new URL(callbackUrl);
    target.searchParams.set('code', code);
    target.searchParams.set('state', state);
    response.writeHead(302, {
      'cache-control': 'no-store',
      location: target.toString(),
      'referrer-policy': 'no-referrer',
    });
    return response.end();
  }

  if (request.method === 'POST' && url.pathname === '/token') {
    if (request.headers['content-type'] !== 'application/x-www-form-urlencoded') {
      return reject(response);
    }
    let body;
    try {
      body = new URLSearchParams(await readBody(request));
    } catch {
      return reject(response);
    }
    const code = body.get('code');
    const grant = code ? codes.get(code) : undefined;
    if (code) codes.delete(code);
    const verifier = body.get('code_verifier') ?? '';
    const challenge = base64url(createHash('sha256').update(verifier).digest());
    if (
      !grant ||
      body.get('client_id') !== clientId ||
      body.get('client_secret') !== clientSecret ||
      body.get('redirect_uri') !== grant.redirectUri ||
      challenge !== grant.challenge
    ) {
      return json(response, 400, { error: 'bad_verification_code' });
    }
    const token = base64url(randomBytes(32));
    tokens.add(token);
    return json(response, 200, {
      access_token: token,
      scope: reportedScope,
      token_type: 'bearer',
    });
  }

  if (request.method === 'GET' && url.pathname === '/user') {
    if (!authorized(request)) return json(response, 401, { message: 'unauthorized' });
    return json(
      response,
      200,
      { id: 4242424242, login: 'linex-local-user', name: 'Local Linex User' },
      providerHeaders(),
    );
  }

  if (request.method === 'GET' && url.pathname === '/user/emails') {
    if (!authorized(request)) return json(response, 401, { message: 'unauthorized' });
    tokens.delete(bearerToken(request));
    return json(
      response,
      200,
      [
        { email: 'Local.User@EXAMPLE.invalid', verified: true, primary: true },
        { email: 'ignored@example.invalid', verified: false, primary: false },
      ],
      providerHeaders(),
    );
  }

  return json(response, 404, { error: 'not_found' });
}

const server = createServer((request, response) => {
  handle(request, response).catch(() => json(response, 500, { error: 'internal_error' }));
});
server.requestTimeout = 10_000;
server.headersTimeout = 5_000;
server.listen(port, '0.0.0.0', () => {
  process.stdout.write('GitHub OAuth behavioral fake ready\n');
});
