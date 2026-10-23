import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  checkRepository,
  findWorkspaceCycle,
  validateApplicationSource,
  validateCrateDirectoryNames,
  validateDomainSource,
  validateManagerEntrypoint,
  validateManagerSource,
  validateMetadata,
  validatePersistenceContextSource,
  validatePersistenceSource,
  validateProviderNeutralSource,
  validateProductionTestIsolation,
} from '../../tooling/checks/rust-boundaries.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));

test('provider payload and generic JSON dispatch types cannot enter inner layers', () => {
  for (const source of [
    'use serde_json::Value;',
    'pub struct PlanePayload;',
    'pub struct GitHubPullRequestResponse;',
    'pub type Raw = serde_json::Map<String, String>;',
  ]) {
    assert.throws(() => validateProviderNeutralSource(source), /provider payload/);
  }
  validateProviderNeutralSource('pub struct WorkItem { pub title: UntrustedText }');
});

test('production modules cannot import the behavioral conformance fixtures', () => {
  assert.throws(
    () =>
      validateProductionTestIsolation(
        '#[path = "../../../tests/contract/providers/mod.rs"] mod fixtures;',
      ),
    /test-only/,
  );
  assert.throws(
    () => validateProductionTestIsolation('include!("tests/contract/providers/fake.rs");'),
    /test-only/,
  );
  validateProductionTestIsolation('use linex_application::ports::providers::TicketProvider;');
});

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
    /crate directories must be exactly application, domain, manager, persistence-postgres/,
  );
});

for (const [name, source] of [
  ['environment', 'use std::env;'],
  ['filesystem', 'use std::{fs, time::SystemTime};'],
  ['network', 'use std::net::TcpStream;'],
  ['process', 'use std::process::Command;'],
  ['framework', 'use axum::Router;'],
  ['secret-memory implementation', 'use zeroize::Zeroizing;'],
]) {
  test(`forbidden domain source dependency ${name} is rejected`, () => {
    assert.throws(
      () => validateDomainSource(source, 'fixture.rs'),
      /fixture\.rs contains forbidden/,
    );
  });
}

test('application may own compiler-resistant protocol-secret memory hygiene', () => {
  assert.doesNotThrow(() => validateApplicationSource('use zeroize::Zeroizing;', 'fixture.rs'));
});

for (const [name, source] of [
  ['environment', 'use std::env;'],
  ['filesystem', 'use std::fs;'],
  ['network', 'use std::net::TcpStream;'],
  ['runtime', 'use tokio::spawn;'],
  ['configuration', 'use url::Url;'],
  ['OpenAPI', 'use utoipa::OpenApi;'],
]) {
  test(`forbidden application source dependency ${name} is rejected`, () => {
    assert.throws(
      () => validateApplicationSource(source, 'fixture.rs'),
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

  assert.throws(
    () => validateMetadata(value),
    /must not depend on linex-application, linex-manager, or linex-persistence-postgres/,
  );
});

test('application-to-manager reverse dependency is rejected', () => {
  const value = metadata();
  workspacePackage(value, 'linex-application').dependencies.push({
    ...syntheticDependency('linex-manager'),
    source: null,
    req: '=0.1.0',
    uses_default_features: true,
    path: `${root}/crates/manager`,
  });

  assert.throws(
    () => validateMetadata(value),
    /linex-application must not depend on linex-manager or linex-persistence-postgres/,
  );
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

test('manager must retain every exact intentional inner-adapter edge', () => {
  const value = metadata();
  const manager = workspacePackage(value, 'linex-manager');
  manager.dependencies = manager.dependencies.filter(
    (dependency) => dependency.name !== 'linex-domain',
  );

  assert.throws(
    () => validateMetadata(value),
    /must depend on the approved application, domain, and persistence crates/,
  );
});

test('Manager source cannot import SQLx or raw PostgreSQL types', () => {
  for (const source of ['use sqlx::PgPool;', 'fn leak(_: PgConnection) {}']) {
    assert.throws(() => validateManagerSource(source, 'fixture.rs'), /PostgreSQL adapter/);
  }
});

test('Manager transport source cannot construct or load raw project authority facts', () => {
  for (const source of [
    'use linex_application::ProjectAuthorityFacts;',
    'repository.project_authority(authenticated, project_id, factory).await;',
  ]) {
    assert.throws(
      () => validateManagerSource(source, 'fixture.rs'),
      /application project-authorization operation/,
    );
  }
});

test('Manager serve cannot load migration credentials or run migrations', () => {
  const prefix = 'async fn serve() -> Result<(), Error> {';
  const suffix = '}\nasync fn migrate() -> Result<(), Error> { Ok(()) }';
  assert.throws(
    () =>
      validateManagerEntrypoint(
        `${prefix} PostgresMigrator::new().migrate().await?; Ok(()) ${suffix}`,
        'fixture.rs',
      ),
    /serve path must never/,
  );
  assert.doesNotThrow(() =>
    validateManagerEntrypoint(`${prefix} start_server().await ${suffix}`, 'fixture.rs'),
  );
});

test('persistence API cannot expose a raw pool or transaction', () => {
  for (const source of [
    'pub fn pool(&self) -> &PgPool { todo!() }',
    "pub async fn transaction(&self) -> Transaction<'_ , Postgres> { todo!() }",
    'pub use sqlx::PgConnection;',
  ]) {
    assert.throws(() => validatePersistenceSource(source, 'fixture.rs'), /outside the adapter/);
  }
});

test('database transaction entry points require typed authorization contexts', () => {
  const safe = `
    pub(crate) async fn begin_tenant(pool: &Pool, context: TenantContext) {}
    pub(crate) async fn begin_platform(pool: &Pool, context: PlatformAdminContext) {}
  `;
  assert.doesNotThrow(() => validatePersistenceContextSource(safe, 'fixture.rs'));
  for (const unsafe of [
    `${safe}\nfn query(organization_id: Option<OrganizationId>) {}`,
    `${safe}\nfn query(is_admin: bool) {}`,
  ]) {
    assert.throws(
      () => validatePersistenceContextSource(unsafe, 'fixture.rs'),
      /nullable tenant ownership or boolean administrator/,
    );
  }
});

test('build dependencies are rejected', () => {
  const value = metadata();
  workspacePackage(value, 'linex-domain').dependencies.push(
    syntheticDependency('thiserror', 'build'),
  );
  assert.throws(() => validateMetadata(value), /must not use build dependency thiserror/);
});
