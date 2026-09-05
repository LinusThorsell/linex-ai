import { createHash, createHmac, randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import http from 'node:http';

const endpoint = new URL(required('LINEX_S3_ENDPOINT'));
const region = required('LINEX_S3_REGION');
const bucket = required('LINEX_S3_BUCKET');
const accessKey = readSecret('LINEX_S3_ACCESS_KEY_FILE');
const secretKey = readSecret('LINEX_S3_SECRET_KEY_FILE');

function required(name) {
  const value = process.env[name];
  if (!value) throw new Error(`missing required setting ${name}`);
  return value;
}

function readSecret(name) {
  const value = readFileSync(required(name), 'utf8').trimEnd();
  if (!value) throw new Error(`${name} points to an empty file`);
  return value;
}

function sha256(value) {
  return createHash('sha256').update(value).digest('hex');
}

function hmac(key, value) {
  return createHmac('sha256', key).update(value).digest();
}

function encodePath(path) {
  return path
    .split('/')
    .map((segment) => encodeURIComponent(segment).replaceAll('!', '%21').replaceAll("'", '%27'))
    .join('/');
}

function signedHeaders(method, pathname, query, body) {
  const now = new Date();
  const amzDate = now.toISOString().replaceAll(/[-:]|\.\d{3}/g, '');
  const date = amzDate.slice(0, 8);
  const payloadHash = sha256(body);
  const host = endpoint.host;
  const canonicalHeaders = `host:${host}\nx-amz-content-sha256:${payloadHash}\nx-amz-date:${amzDate}\n`;
  const names = 'host;x-amz-content-sha256;x-amz-date';
  const canonicalRequest = `${method}\n${encodePath(pathname)}\n${query}\n${canonicalHeaders}\n${names}\n${payloadHash}`;
  const scope = `${date}/${region}/s3/aws4_request`;
  const toSign = `AWS4-HMAC-SHA256\n${amzDate}\n${scope}\n${sha256(canonicalRequest)}`;
  const dateKey = hmac(Buffer.from(`AWS4${secretKey}`), date);
  const regionKey = hmac(dateKey, region);
  const serviceKey = hmac(regionKey, 's3');
  const signingKey = hmac(serviceKey, 'aws4_request');
  const signature = createHmac('sha256', signingKey).update(toSign).digest('hex');
  return {
    authorization: `AWS4-HMAC-SHA256 Credential=${accessKey}/${scope}, SignedHeaders=${names}, Signature=${signature}`,
    host,
    'x-amz-content-sha256': payloadHash,
    'x-amz-date': amzDate,
  };
}

function request(method, pathname, body = Buffer.alloc(0), signed = true) {
  const separator = pathname.indexOf('?');
  const pathOnly = separator === -1 ? pathname : pathname.slice(0, separator);
  const rawQuery = separator === -1 ? '' : pathname.slice(separator + 1);
  const query = rawQuery === 'policy' ? 'policy=' : rawQuery;
  const headers = signed ? signedHeaders(method, pathOnly, query, body) : {};
  if (body.length > 0) headers['content-length'] = String(body.length);
  return new Promise((resolve, reject) => {
    const operation = http.request(
      {
        protocol: endpoint.protocol,
        hostname: endpoint.hostname,
        port: endpoint.port,
        method,
        path: `${encodePath(pathOnly)}${rawQuery ? `?${rawQuery}` : ''}`,
        headers,
      },
      (response) => {
        const chunks = [];
        response.on('data', (chunk) => chunks.push(chunk));
        response.on('end', () =>
          resolve({ status: response.statusCode, body: Buffer.concat(chunks) }),
        );
      },
    );
    operation.setTimeout(10_000, () => operation.destroy(new Error('S3 request timed out')));
    operation.on('error', reject);
    operation.end(body);
  });
}

function expectStatus(response, allowed, operation) {
  if (!allowed.includes(response.status)) {
    throw new Error(`${operation} failed with bounded HTTP status ${response.status}`);
  }
}

async function initialize() {
  const head = await request('HEAD', `/${bucket}`);
  if (head.status === 404) {
    expectStatus(await request('PUT', `/${bucket}`), [200], 'private bucket creation');
  } else {
    expectStatus(head, [200], 'private bucket lookup');
  }
  const policy = await request('GET', `/${bucket}?policy`);
  expectStatus(policy, [404], 'absence of public bucket policy');
  console.log('private local S3 bucket is initialized');
}

async function roundtrip() {
  await initialize();
  const key = `smoke/${randomUUID().replaceAll('-', '')}`;
  const path = `/${bucket}/${key}`;
  const expected = Buffer.from('linex-m1.5-synthetic-object-round-trip\n', 'utf8');
  let uploaded = false;
  try {
    expectStatus(await request('PUT', path, expected), [200], 'object upload');
    uploaded = true;
    const downloaded = await request('GET', path);
    expectStatus(downloaded, [200], 'object download');
    if (sha256(downloaded.body) !== sha256(expected)) {
      throw new Error('downloaded object hash did not match the uploaded bytes');
    }
    const anonymous = await request('GET', path, Buffer.alloc(0), false);
    expectStatus(anonymous, [401, 403], 'anonymous object denial');
  } finally {
    if (uploaded) expectStatus(await request('DELETE', path), [204], 'exact object cleanup');
  }
  expectStatus(await request('HEAD', path), [404], 'deleted object lookup');
  console.log('private S3 upload/download/hash/anonymous-denial/delete round trip passed');
}

const command = process.argv[2];
if (command === 'init') await initialize();
else if (command === 'roundtrip') await roundtrip();
else throw new Error('expected command init or roundtrip');
