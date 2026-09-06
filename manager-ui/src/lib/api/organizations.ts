import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure, type SafeApiFailure } from './client';
import {
  addAdminMember,
  addMember,
  changeAdminMember,
  changeMember,
  createOrganization,
  getAdminOrganization,
  getAdminUser,
  getOrganization,
  listAdminMembers,
  listAdminOrganizations,
  listCurrentOrganizations,
  listMembers,
  reactivateOrganization,
  reactivateUser,
  removeAdminMember,
  removeMember,
  renameAdminOrganization,
  renameOrganization,
  suspendOrganization,
  suspendUser,
} from './generated/sdk.gen';
import type {
  AddMembershipRequest,
  AdminMembershipPageResponse,
  CurrentOrganizationPageResponse,
  MembershipPageResponse,
  OrganizationCreationResponse,
  OrganizationPageResponse,
  OrganizationResponse,
  OrganizationRoleDto,
  UserResponse,
} from './generated/types.gen';

type FieldsResult<T> = {
  data?: T;
  error?: unknown;
  response?: Response;
};

export type UiApiResult<T> =
  { ok: true; value: T; status: number } | { ok: false; failure: SafeApiFailure; status?: number };

function readResult<T>(result: FieldsResult<T>): UiApiResult<T> {
  if (result.data !== undefined) {
    return { ok: true, value: result.data, status: result.response?.status ?? 200 };
  }
  if (result.response?.status === 204) {
    return { ok: true, value: undefined as T, status: 204 };
  }
  return {
    ok: false,
    failure: safeApiFailure(result.error),
    status: result.response?.status,
  };
}

async function read<T>(request: Promise<FieldsResult<T>>): Promise<UiApiResult<T>> {
  try {
    return readResult(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}

async function mutate<T>(
  request: (csrfToken: string) => Promise<FieldsResult<T>>,
): Promise<UiApiResult<T>> {
  const result = await runAuthenticatedMutation(request);
  if (result.kind !== 'response') {
    return {
      ok: false,
      failure: result.failure,
      status: result.kind === 'already_inactive' ? 401 : undefined,
    };
  }
  return readResult(result.result);
}

function pageQuery(cursor?: string) {
  return cursor ? { limit: 100, cursor } : { limit: 100 };
}

export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

function entityTag(revision: number): string {
  return `"rev-${revision}"`;
}

export function loadCurrentOrganizations(cursor?: string) {
  return read<CurrentOrganizationPageResponse>(
    listCurrentOrganizations({ client: managerClient, query: pageQuery(cursor) }),
  );
}

export function loadOrganization(organizationId: string) {
  return read<OrganizationResponse>(
    getOrganization({ client: managerClient, path: { organization_id: organizationId } }),
  );
}

export function loadMembers(organizationId: string, cursor?: string) {
  return read<MembershipPageResponse>(
    listMembers({
      client: managerClient,
      path: { organization_id: organizationId },
      query: pageQuery(cursor),
    }),
  );
}

export function renameOwnedOrganization(
  organizationId: string,
  revision: number,
  displayName: string,
) {
  return mutate<OrganizationResponse>((csrfToken) =>
    renameOrganization({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: { 'X-CSRF-Token': csrfToken, 'If-Match': entityTag(revision) },
      body: { display_name: displayName },
    }),
  );
}

export function addOwnedMember(
  organizationId: string,
  request: AddMembershipRequest,
  idempotencyKey: string,
) {
  return mutate((csrfToken) =>
    addMember({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: { 'X-CSRF-Token': csrfToken, 'Idempotency-Key': idempotencyKey },
      body: request,
    }),
  );
}

export function changeOwnedMember(
  organizationId: string,
  membershipId: string,
  revision: number,
  role: OrganizationRoleDto,
) {
  return mutate((csrfToken) =>
    changeMember({
      client: managerClient,
      path: { organization_id: organizationId, membership_id: membershipId },
      headers: { 'X-CSRF-Token': csrfToken, 'If-Match': entityTag(revision) },
      body: { role },
    }),
  );
}

export function removeOwnedMember(organizationId: string, membershipId: string, revision: number) {
  return mutate<void>((csrfToken) =>
    removeMember({
      client: managerClient,
      path: { organization_id: organizationId, membership_id: membershipId },
      headers: { 'X-CSRF-Token': csrfToken, 'If-Match': entityTag(revision) },
    }),
  );
}

export function loadAdminOrganizations(cursor?: string) {
  return read<OrganizationPageResponse>(
    listAdminOrganizations({ client: managerClient, query: pageQuery(cursor) }),
  );
}

export function createAdminOrganization(
  displayName: string,
  firstOwnerEmail: string,
  idempotencyKey: string,
) {
  return mutate<OrganizationCreationResponse>((csrfToken) =>
    createOrganization({
      client: managerClient,
      headers: { 'X-CSRF-Token': csrfToken, 'Idempotency-Key': idempotencyKey },
      body: { display_name: displayName, first_owner_email: firstOwnerEmail },
    }),
  );
}

export function loadAdminOrganization(organizationId: string, reason: string) {
  return read<OrganizationResponse>(
    getAdminOrganization({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: { 'X-Linex-Admin-Reason': reason },
    }),
  );
}

export function loadAdminMembers(organizationId: string, reason: string, cursor?: string) {
  return read<AdminMembershipPageResponse>(
    listAdminMembers({
      client: managerClient,
      path: { organization_id: organizationId },
      query: pageQuery(cursor),
      headers: { 'X-Linex-Admin-Reason': reason },
    }),
  );
}

export function renameOrganizationAsAdmin(
  organizationId: string,
  revision: number,
  displayName: string,
  reason: string,
) {
  return mutate<OrganizationResponse>((csrfToken) =>
    renameAdminOrganization({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'If-Match': entityTag(revision),
        'X-Linex-Admin-Reason': reason,
      },
      body: { display_name: displayName },
    }),
  );
}

export function transitionAdminOrganization(
  organizationId: string,
  revision: number,
  target: 'active' | 'suspended',
  reason: string,
) {
  const operation = target === 'active' ? reactivateOrganization : suspendOrganization;
  return mutate<OrganizationResponse>((csrfToken) =>
    operation({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'If-Match': entityTag(revision),
        'X-Linex-Admin-Reason': reason,
      },
      body: {},
    }),
  );
}

export function addMemberAsAdmin(
  organizationId: string,
  request: AddMembershipRequest,
  reason: string,
  idempotencyKey: string,
) {
  return mutate((csrfToken) =>
    addAdminMember({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'Idempotency-Key': idempotencyKey,
        'X-Linex-Admin-Reason': reason,
      },
      body: request,
    }),
  );
}

export function changeMemberAsAdmin(
  organizationId: string,
  membershipId: string,
  revision: number,
  role: OrganizationRoleDto,
  reason: string,
) {
  return mutate((csrfToken) =>
    changeAdminMember({
      client: managerClient,
      path: { organization_id: organizationId, membership_id: membershipId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'If-Match': entityTag(revision),
        'X-Linex-Admin-Reason': reason,
      },
      body: { role },
    }),
  );
}

export function removeMemberAsAdmin(
  organizationId: string,
  membershipId: string,
  revision: number,
  reason: string,
) {
  return mutate<void>((csrfToken) =>
    removeAdminMember({
      client: managerClient,
      path: { organization_id: organizationId, membership_id: membershipId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'If-Match': entityTag(revision),
        'X-Linex-Admin-Reason': reason,
      },
    }),
  );
}

export function loadAdminUser(userId: string, reason: string) {
  return read<UserResponse>(
    getAdminUser({
      client: managerClient,
      path: { user_id: userId },
      headers: { 'X-Linex-Admin-Reason': reason },
    }),
  );
}

export async function transitionAdminUser(
  userId: string,
  target: 'active' | 'suspended',
  reason: string,
): Promise<UiApiResult<UserResponse>> {
  const current = await loadAdminUser(userId, reason);
  if (!current.ok) return current;
  const operation = target === 'active' ? reactivateUser : suspendUser;
  return mutate<UserResponse>((csrfToken) =>
    operation({
      client: managerClient,
      path: { user_id: userId },
      headers: {
        'X-CSRF-Token': csrfToken,
        'If-Match': entityTag(current.value.revision),
        'X-Linex-Admin-Reason': reason,
      },
      body: {},
    }),
  );
}
