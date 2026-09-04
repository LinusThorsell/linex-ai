/**
 * Build the pinned Manager API client configuration.
 *
 * Generated files under `src/lib/api/generated` are replaced as a unit and
 * must never be edited by hand.
 *
 * @param {string} input
 * @param {string} output
 * @returns {import('@hey-api/openapi-ts').UserConfig}
 */
export function managerClientConfig(input, output) {
  return {
    input,
    output: {
      clean: true,
      header: '// Generated from openapi/manager-v1.json. Do not edit.',
      path: output,
      tsConfigPath: './manager-ui/tsconfig.json',
    },
    plugins: [
      '@hey-api/typescript',
      {
        client: '@hey-api/client-fetch',
        name: '@hey-api/sdk',
      },
      {
        baseUrl: false,
        bundle: true,
        name: '@hey-api/client-fetch',
        throwOnError: false,
      },
    ],
  };
}

export default managerClientConfig(
  './openapi/manager-v1.json',
  './manager-ui/src/lib/api/generated',
);
