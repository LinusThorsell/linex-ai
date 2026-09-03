import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  checkRepository,
  findWorkspaceCycle,
  validateCrateDirectoryNames,
  validateDomainSource,
  validateMetadata,
} from '../../tooling/checks/rust-boundaries.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));

function metadata() {
  return JSON.parse(
    execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
      cwd: root,
      encoding: 'utf8',
    }),
  );
}

function workspacePackage(value, name) {
  return value.packages.find((pkg) => pkg.name === name);
}

function syntheticDependency(name, kind = null) {
  return {
    name,
    source: 'registry+https://github.com/rust-lang/crates.io-index',
    req: '=1.0.0',
    kind,
    rename: null,
    optional: false,
    uses_default_features: false,
    features: [],
    target: null,
    registry: null,
    path: null,
  };
}

test('actual Rust dependency boundaries pass', () => {
  checkRepository();
});

test('later-package and untracked crate directories are rejected', () => {
  assert.throws(
    () => validateCrateDirectoryNames(['application', 'domain', 'provider-plane']),
    /crate directories must be exactly application, domain/,
  );
});

for (const [name, source] of [
  ['environment', 'use std::env;'],
  ['filesystem', 'use std::{fs, time::SystemTime};'],
  ['network', 'use std::net::TcpStream;'],
  ['process', 'use std::process::Command;'],
  ['framework', 'use axum::Router;'],
]) {
  test(`forbidden domain source dependency ${name} is rejected`, () => {
    assert.throws(
      () => validateDomainSource(source, 'fixture.rs'),
      /fixture\.rs contains forbidden/,
    );
  });
}

test('pure domain and system-time conversion imports remain allowed', () => {
  assert.doesNotThrow(() =>
    validateDomainSource(
      'use core::fmt;\nuse std::time::SystemTime;\nuse serde::Serialize;',
      'fixture.rs',
    ),
  );
});

test('domain-to-application reverse dependency is rejected', () => {
  const value = metadata();
  const application = workspacePackage(value, 'linex-application');
  const domain = workspacePackage(value, 'linex-domain');
  application.dependencies = application.dependencies.filter(
    (dependency) => dependency.name !== 'linex-domain',
  );
  domain.dependencies.push({
    ...syntheticDependency('linex-application'),
    source: null,
    req: '=0.1.0',
    uses_default_features: true,
    path: `${root}/crates/application`,
  });

  assert.throws(() => validateMetadata(value), /must not depend on linex-application/);
});

test('cycle detection identifies a complete dependency path', () => {
  const cycle = findWorkspaceCycle([
    { name: 'domain', dependencies: [{ name: 'application' }] },
    { name: 'application', dependencies: [{ name: 'domain' }] },
  ]);
  assert.deepEqual(cycle, ['application', 'domain', 'application']);
});

for (const dependency of ['axum', 'octocrab', 'sqlx', 'aws-sdk-s3']) {
  test(`forbidden framework, provider, persistence, or SDK dependency ${dependency} is rejected`, () => {
    const value = metadata();
    workspacePackage(value, 'linex-domain').dependencies.push(syntheticDependency(dependency));
    assert.throws(() => validateMetadata(value), new RegExp(`forbidden dependency ${dependency}`));
  });
}

test('build dependencies are rejected', () => {
  const value = metadata();
  workspacePackage(value, 'linex-domain').dependencies.push(
    syntheticDependency('thiserror', 'build'),
  );
  assert.throws(() => validateMetadata(value), /must not use build dependency thiserror/);
});
