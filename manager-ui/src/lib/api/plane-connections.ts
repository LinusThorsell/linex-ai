import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import {
  createPlaneConnection,
  listPlaneConnections,
  readPlaneConnection,
  readPlaneOperation,
  removePlaneConnection,
  requestPlaneOperation,
} from './generated/sdk.gen';
import type {
  CreatePlaneConnectionRequestWritable,
  PlaneConnectionPageResponse,
  PlaneConnectionResponse,
  PlaneOperationResponse,
  RequestPlaneOperationRequest,
} from './generated/types.gen';
import type { UiApiResult } from './organizations';

type ApiFields<T> = { data?: T; error?: unknown; response?: Response };
type CurrentScope = () => boolean;

function result<T>(response: ApiFields<T>): UiApiResult<T> {
  if (response.data !== undefined) {
    return { ok: true, value: response.data, status: response.response?.status ?? 200 };
  }
  if (response.response?.status === 204) {
    return { ok: true, value: undefined as T, status: 204 };
  }
  return {
    ok: false,
    failure: safeApiFailure(response.error),
    status: response.response?.status,
  };
}

async function read<T>(request: Promise<ApiFields<T>>): Promise<UiApiResult<T>> {
  try {
    return result(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}

async function mutate<T>(
  current: CurrentScope,
  request: (csrf: string) => Promise<ApiFields<T>>,
): Promise<UiApiResult<T>> {
  const response = await runAuthenticatedMutation((csrf) => {
    // CSRF acquisition and its retry can finish after the user changes tenant.
    // Recheck immediately before dispatch, as well as at the component boundary.
    if (!current()) return Promise.resolve({ error: undefined });
    return request(csrf);
  });
  if (response.kind !== 'response') {
    return {
      ok: false,
      failure: response.failure,
      status: response.kind === 'already_inactive' ? 401 : undefined,
    };
  }
  return result(response.result);
}

export function loadPlaneConnections(organizationId: string, cursor?: string) {
  return read<PlaneConnectionPageResponse>(
    listPlaneConnections({
      client: managerClient,
      path: { organization_id: organizationId },
      query: cursor ? { limit: 25, cursor } : { limit: 25 },
    }),
  );
}

export function loadPlaneConnection(organizationId: string, connectionId: string) {
  return read<PlaneConnectionResponse>(
    readPlaneConnection({
      client: managerClient,
      path: { organization_id: organizationId, connection_id: connectionId },
    }),
  );
}

export function addPlaneConnection(
  organizationId: string,
  body: CreatePlaneConnectionRequestWritable,
  key: string,
  current: CurrentScope,
) {
  return mutate<PlaneConnectionResponse>(current, (csrf) =>
    createPlaneConnection({
      client: managerClient,
      path: { organization_id: organizationId },
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': key },
      body,
    }),
  );
}

export function deletePlaneConnection(
  organizationId: string,
  connectionId: string,
  revision: number,
  current: CurrentScope,
) {
  return mutate<void>(current, (csrf) =>
    removePlaneConnection({
      client: managerClient,
      path: { organization_id: organizationId, connection_id: connectionId },
      headers: { 'X-CSRF-Token': csrf, 'If-Match': `"rev-${revision}"` },
    }),
  );
}

export function beginPlaneOperation(
  organizationId: string,
  connectionId: string,
  revision: number,
  body: RequestPlaneOperationRequest,
  key: string,
  current: CurrentScope,
) {
  return mutate<PlaneOperationResponse>(current, (csrf) =>
    requestPlaneOperation({
      client: managerClient,
      path: { organization_id: organizationId, connection_id: connectionId },
      headers: {
        'X-CSRF-Token': csrf,
        'If-Match': `"rev-${revision}"`,
        'Idempotency-Key': key,
      },
      body,
    }),
  );
}

export function loadPlaneOperation(
  organizationId: string,
  connectionId: string,
  operationId: string,
) {
  return read<PlaneOperationResponse>(
    readPlaneOperation({
      client: managerClient,
      path: {
        organization_id: organizationId,
        connection_id: connectionId,
        operation_id: operationId,
      },
    }),
  );
}
