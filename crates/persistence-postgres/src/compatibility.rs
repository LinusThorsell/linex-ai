//! Independent PostgreSQL server, identity, schema, privilege, and history checks.

use std::fmt::Write as _;

use sha2::{Digest, Sha384};
use sqlx::{PgConnection, Row, migrate::Migrator};

use crate::{
    PersistenceError, PersistenceErrorKind,
    migrations::{MAX_SCHEMA_VERSION, MIN_SCHEMA_VERSION, embedded_migrator},
};

const MIN_POSTGRES_VERSION_NUM: i32 = 180_006;
const MAX_POSTGRES_VERSION_NUM_EXCLUSIVE: i32 = 190_000;

/// SHA-384 over each policy's complete canonical `USING` and `WITH CHECK`
/// expressions as rendered by supported PostgreSQL 18 under the verified
/// runtime search path. Absence and expression byte lengths are domain-separated
/// before hashing. Names, commands, roles, and permissiveness are checked
/// independently below.
const EXPECTED_POLICY_EXPRESSION_DIGESTS: &[(&str, &str, &str)] = &[
    (
        "audit_events",
        "audit_codex_attempt_cleanup",
        "d5e4d1a8d771309d16f7e9703e28ccea3d155da3e017fc5cb2fec050bbae0b1bdf43f2900586a1503aba8a9fff252c67",
    ),
    (
        "audit_events",
        "audit_codex_execution_use",
        "8d2d691599c25a7e49946c2cab29dcc7dd265a636a5398e064cc7c61c56d766884951e9d3025d10136bd94b77cb93c8c",
    ),
    (
        "audit_events",
        "audit_credential_rotation_denied",
        "b4cf7021a2a65fce40311f0a8f21392b3dfb4ea8b01c9024d843d9ef814289e8991b389b5aeefc7edc40a5b4c71ac274",
    ),
    (
        "audit_events",
        "audit_events_insert_policy",
        "b972bb429a84e1e691971a11d20be673bcc6b08cba8badee2014d2786c02c6977101ff17afdc3fd96465e42f8a761ff2",
    ),
    (
        "audit_events",
        "audit_github_system_insert",
        "bf7bcfd54475a99fb5702225f95bdc777b1aa10c2ef921fa96e2887ab17e62fef169f116aa55836a5484001e0324d736",
    ),
    (
        "audit_events",
        "audit_plane_work_task_create",
        "21e967d75ba3b8ecdd2fb1b63b9bbe94bab7a9a689307facc11bc5f1876c44bededcaebff7c56bf3f1db3f1e4288d4d6",
    ),
    (
        "audit_events",
        "audit_secret_execution_use",
        "76a1415bcb46aa0d848cde03a585ceeb4d67e8abbe4f81b491a34af9cfbdad2de22a7d406d81798f0408d82ee236cbce",
    ),
    (
        "audit_events",
        "audit_workflow_manager_transition",
        "28134077d69ce0ba846abe264bf62329afebd7458a059fb6ac037abac2dd933ef80a642dc6808db17804080db93c1697",
    ),
    (
        "codex_credential_heads",
        "codex_heads_manager_read",
        "312df899fedb143eb9dbe0cc0dd22b11bb023f3718e9ee2109114ac719467034f309fd3a922986537e2282c217b6d793",
    ),
    (
        "codex_credential_heads",
        "codex_heads_operator",
        "bc7557f2cee584fe67933aa801920082f9b96ad75ef4ea415072a3d3d6deb70e94674283fa73d5f8730c8f2a24886a20",
    ),
    (
        "codex_credential_heads",
        "codex_heads_owner",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "codex_credential_versions",
        "codex_versions_execution_read",
        "f5de805ce2dae0ad1505413d84f4066882cc4a742e43ba14de818aa0490c854d953e2ab49f06c427e3a29706d120e9fb",
    ),
    (
        "codex_credential_versions",
        "codex_versions_owner_write",
        "6d00e0bfb28bb79c685e9b0c7c575c01cea85cc6d58862939ca958c91bdbc10ec3ffcf85a1674a8d40fa0e23da2f1288",
    ),
    (
        "codex_credential_versions",
        "codex_versions_owners_read",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "codex_credential_versions",
        "codex_versions_rotation",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "codex_device_attempts",
        "codex_attempts_actor",
        "9c78712cb1a043c3b442b69b478350d7e1e7e427f6d9068b55e4cf1d75dbf5e9d09a9185fc22ac6a2cb26d680ad82ba0",
    ),
    (
        "codex_device_attempts",
        "codex_attempts_cleanup_read",
        "413ffed1f2910436c4b010a2a4c95b274ab269bc33378280f1428f6feaf72adf9c9098cccf6fa7038fef24dfda934342",
    ),
    (
        "codex_device_attempts",
        "codex_attempts_cleanup_update",
        "9fddfda255d85ed9fc6beeaa045753fb05d60dfe7a7a6e55fc9dac61a51fca0a3179d43da02e5688623308ea6639b2d3",
    ),
    (
        "codex_device_attempts",
        "codex_attempts_rotation_read",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "codex_device_attempts",
        "codex_attempts_rotation_update",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "codex_execution_uses",
        "codex_execution_uses_manager",
        "d5d0de9558590b3a35ac17d41834d936d975761e08c414952a7db7745db6781ffa95d3bdaafa730ed78261115c01881d",
    ),
    (
        "codex_queue_reconciliation",
        "codex_queue_dispatch",
        "7dac9171d8ad4b87b0400b98ae51999195583496ccafc0fa5e076ac3f792da97a3b664e19666eeccf712ae2859a3836e",
    ),
    (
        "codex_queue_reconciliation",
        "codex_queue_tenant",
        "d397eea891b139c970a6741fdd9ccfd3a9fb8b83149dd26ecfe61e5e5ca987cd4ca74911c2018a5ead813354f62b7309",
    ),
    (
        "codex_refresh_current",
        "codex_refresh_execution_read",
        "8ebb40944775c2d17054536f677ba860ad41e4c806452b7cde930122e0ae6d47fefcc5e45ebde97d8845a51241fd4ff6",
    ),
    (
        "codex_refresh_current",
        "codex_refresh_insert",
        "05d296833b95504f4a7922dedd8071dfe9335e8a8d414c52d5d1430b46362d65b0da588407206b9b982f9c49e8ce9f41",
    ),
    (
        "codex_refresh_current",
        "codex_refresh_owner_read",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "codex_refresh_current",
        "codex_refresh_rotation",
        "9427a34c8104eba5b5bb770a758600515aabd920ded59de5008d04afea82de302499dded2e74047b17259e660b8b189f",
    ),
    (
        "codex_refresh_current",
        "codex_refresh_update",
        "203bbacac4a9bf8e529c67677bc63e641387151c3a8e1a62f8112f344f87b969c59a30bfa216706e12057b57e60ee426",
    ),
    (
        "codex_use_state",
        "codex_state_manager",
        "8ebb40944775c2d17054536f677ba860ad41e4c806452b7cde930122e0ae6d47fefcc5e45ebde97d8845a51241fd4ff6",
    ),
    (
        "codex_use_state",
        "codex_state_read",
        "3fb3ef13fa8ec24f534071d4c9eb27c1639a53d570446cee071c41d3d3293120482dde14388cf47417c18799202c19d4",
    ),
    (
        "credential_key_references",
        "credential_key_catalog_insert",
        "2a5ffe62607d3702c10a2e5d5c492c161d80931ab346f56586d41c9e01996781ebbf07d338d45b0bdfa609b9f57343c0",
    ),
    (
        "credential_key_references",
        "credential_key_catalog_read",
        "e188a4ad5570d2ec2fa2b57362f8f8c2e255731cd55a5e448c3737e74c13567c6535aa292b755ae00040e6f36145852a",
    ),
    (
        "credential_key_references",
        "credential_key_catalog_retire",
        "115d66c4d6c9f9b8fd8e1bc936bf41b9c7ea4991847207887d7772518084598b18e38a073e5170d3ab00c7555412705d",
    ),
    (
        "credential_key_rotations",
        "credential_key_operations_dispatch_read",
        "f700fbbf57a7adf1d13a95044855039cdd6c328df3e89f133f6c0df6cab7b54952cf48bf23d1f23f8d228116640e10d4",
    ),
    (
        "credential_key_rotations",
        "credential_key_operations_dispatch_reject",
        "7aa34361e78af616c78899daed1adf87c3f0839a9591e442923a68d176bd02fc955de0d4baa4637b4bb414023d8446c1",
    ),
    (
        "credential_key_rotations",
        "credential_key_operations_platform",
        "fdc848026df78e4d8936988e5b6da2368f29f7bc6cfa8f179b594b0f7316e4c73f87baa7096fe3f112f8b8f7f989aa09",
    ),
    (
        "credential_key_write_gate",
        "credential_key_gate_read",
        "e188a4ad5570d2ec2fa2b57362f8f8c2e255731cd55a5e448c3737e74c13567c6535aa292b755ae00040e6f36145852a",
    ),
    (
        "credential_key_write_gate",
        "credential_key_gate_update",
        "fdc848026df78e4d8936988e5b6da2368f29f7bc6cfa8f179b594b0f7316e4c73f87baa7096fe3f112f8b8f7f989aa09",
    ),
    (
        "execution_assignments",
        "execution_assignments_append",
        "fbe11e41833b389eabe2a7e037673258a0f43f33d1c039d30e219740277cebfbe838ba22e770a657d906cc85d8fa9565",
    ),
    (
        "execution_assignments",
        "execution_assignments_read",
        "d148b02e36fd0302aa37585bba58df086b7eb9b3f3d22ef418cdd68407a9d76ec60965b5bb1615d5e463a7bc0c1bd272",
    ),
    (
        "execution_corrections",
        "execution_corrections_append",
        "584565259249fbd968192f633b253938a00ecf6e802a12beb566f02176d6cc983266d25858b0d4ce7dd8db5ac7866b67",
    ),
    (
        "execution_corrections",
        "execution_corrections_read",
        "7bff37a20b7ea0fe5f498628ae5463e2e56a18f5100f217816eb148f5c29e8a68af2fea01d7a1f79b817b19b558bd681",
    ),
    (
        "execution_events",
        "execution_events_append",
        "beab5ac41ffb2720bdd1967998de028baaaac9e2385507644c415f46cee07e746326fd76f5f362392966c669940f3cf7",
    ),
    (
        "execution_events",
        "execution_events_read",
        "12accff0c9927d209c31ae4cdff8f8d136e3e04eb1b19900939dca5cee9ec924a2aa8c16205e23f834aae40d7e9003fe",
    ),
    (
        "execution_results",
        "execution_results_append",
        "17bae293c951eeef260a2f8e549490d8d5b90d4459c2a7c2fcdd20eb841aeacdc87a6bc150989fbb098027e0126344f6",
    ),
    (
        "execution_results",
        "execution_results_read",
        "00c9cd19feec01f5de06c33bf58227e1a38adacb1885520adee99f71a1b74973b3d3dd04175fc1fa951863901ee3c95a",
    ),
    (
        "execution_runtime",
        "execution_runtime_append",
        "d925740a5701f202a525ca3ecb654b713be0f503a968d84da536d4c3b82e45a546239d0a0a68d17e4102a0926dc8ed56",
    ),
    (
        "execution_runtime",
        "execution_runtime_mutate",
        "be44b5b4d6dc42671304e2b8725b80bf7934c90c25935eceeca925b4a3e269e5a2cf6a0c59e84267d1f677e122fcc8df",
    ),
    (
        "execution_runtime",
        "execution_runtime_read",
        "b6b3e5d060d4436864136d59ac6a454ba48c07d75f14ff75f1c3e0490434dbc46c3bc5fae553ac0819bdab393f27ee3c",
    ),
    (
        "execution_secret_pins",
        "execution_secret_pins_authorized_insert",
        "e64e86f58100e717405dc041c17c59173c59c77888008b7e751573df2b5bb5a8d00e7b60e2e949a6a220f8cdba1dd2d1",
    ),
    (
        "execution_secret_pins",
        "execution_secret_pins_manager",
        "312df899fedb143eb9dbe0cc0dd22b11bb023f3718e9ee2109114ac719467034f309fd3a922986537e2282c217b6d793",
    ),
    (
        "execution_snapshot_items",
        "execution_snapshot_items_append",
        "f459d723a63154564058724c0001109bfebc5eef79abb2e7100e38cfbe985f3f6adc15c3777d1bf427cf56b5576d45b2",
    ),
    (
        "execution_snapshot_items",
        "execution_snapshot_items_read",
        "ebf88e3ed8843c2587ca4f69dc42ddad75ff48e4cf53a8eb13570219027d7fdf09673cc1cd719bd8eb2b6b588e3cee7a",
    ),
    (
        "execution_snapshot_items",
        "execution_snapshot_items_sealed",
        "b94121b32e12a1cd8275151c99569737e1c3fa9291aa5d8a8661393b1ffc0f38c320bc2ef21c71bf8c8d6560686dcc9e",
    ),
    (
        "execution_snapshots",
        "execution_snapshots_append",
        "53b2b7734961e28b21048aaf897bf4d40c235d00ad7d6bfd920ad5ec410d84789cd6a847f3ff71cbd511f87d71d3afd8",
    ),
    (
        "execution_snapshots",
        "execution_snapshots_read",
        "a9960eb2b9fe8d6618b70b946247c99536bbb274f59d03fe47263ed0965529dd358e7eb8251b2ffccb2a95351c8dab74",
    ),
    (
        "execution_stage_results",
        "execution_stage_results_append",
        "69344aa119f82afa5596cbf0c5aa50157f6d581f0dcd7b7c45026be5dffcde1aa463f09c9880276a4978c2a852d8f31f",
    ),
    (
        "execution_stage_results",
        "execution_stage_results_read",
        "11b7a1d84c3892f0f30889a8aed0f93f5f8529cc7bf5920f02da390f2a6978509d4d32cecf4cd3ff1c1eac5c4bd99634",
    ),
    (
        "executions",
        "executions_append",
        "45f4efe9c1a19c29cc903b61c6689d0ad4824b3d0deef4348216e23655f2600d1493159c5d9800698f0884d46d8571ad",
    ),
    (
        "executions",
        "executions_read",
        "46784588b7c90450d699c3f9affda292820b2f76901f3faf232edf95506ef302d65f40cd8c4663f4fd3447820c369387",
    ),
    (
        "github_app_user_budgets",
        "github_app_user_budgets_actor",
        "af2667e5d4c10d27ba7a8f1f0ecc3c3144fdac420902cc292376ad1d2871c68d1007cec715fe5256d9116c884e6db3bd",
    ),
    (
        "github_app_user_budgets",
        "github_app_user_budgets_discovery_actor",
        "be24365f50426fb7959cceebba9fe7bae490e1a12836b70642c4795d80e08420a46bd568a3ee51ddd6b14bc9f22f4c65",
    ),
    (
        "github_connection_idempotency",
        "github_connection_idempotency_owner",
        "beb9a0b1a37633665d624bd76413e6546396fcbb861147b139a96f253f10bfd01def164b8919e3254e03b30c31468848",
    ),
    (
        "github_connection_observations",
        "github_connection_observations_owner",
        "c35b0a893f6c9e226fe3c5c332560e8779ed2cbba5f360c017e7bf8baf3a9a11b5de3f6032ad216cd93bfebf6a070f99",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_owner",
        "7386dd2467dbd77705e26311740db5f8f187c4f5e44be2c4579cc9cfda05617eea1fa25067af48364aaea814059b8d47",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_rotation_read",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_rotation_update",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_system_invalidate",
        "1328d99b21930e58b7cbe1994054a4ae3500f429fa7dcce975406f31ea060bc7dfb3fdc41ad0d8c74b8cbf80eb18f55d",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_system_read",
        "9895b523c40856c166254cef2c8a8b04063c90be3af933655e37b52f1d9369a84e7898a75c4fb2ad2e7fd174659be257",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_writer",
        "c10e69ea5846283322c113df8f58ca2f53bddd00e7907224d9206e652b1dc0a2c38cd50c9fa89a9f0d31ca609f8d4591",
    ),
    (
        "github_connection_operations",
        "github_connection_operations_writer_update",
        "16397db49206ae7122a9d625a6437ace8334906dd919dba5a00c57b9bb25c67731eb7b52a956fe5edafd07dc2978f840",
    ),
    (
        "github_connections",
        "github_connections_owner",
        "37e177b48b645318196b6b75f5fdb57dd37c787b678881c3700cda970567bcd329ec061f1c1a0d737508aba182a7e33f",
    ),
    (
        "github_connections",
        "github_connections_plane_work_read",
        "60236d4fcc4b6a62cc4e0301b7f787efef85b5b7355ae1b861105d1a74f7eb5b676a7f0df6d21dcf4b9fb7bd2a0d8950",
    ),
    (
        "github_connections",
        "github_connections_project_configuration",
        "82b65d6de28a09a3d1d1904d96368934827e5cf447defee6810cdad5d1fa1ca4922226b6840ee5a9e7f3ff99938277d9",
    ),
    (
        "github_connections",
        "github_connections_system_invalidate",
        "4c079fec64e8ea4cda312d363e7fd976541846f12b2ef22b57add759ed74f6f4c7db5661d055fd7891ff0a997587948c",
    ),
    (
        "github_connections",
        "github_connections_system_read",
        "7981080bac18f7b995c093a998fdf0b43bd16278fb3e7408dfe316a42d91a6d2e250b678703d15044c26599d11b2a182",
    ),
    (
        "github_identities",
        "github_identities_insert_policy",
        "f15e192e1212a822e61ca78d974bc95ad555331b78ba5f43723203087c325442309720fcd6c41bd35daac605511e4020",
    ),
    (
        "github_identities",
        "github_identities_owner_maintenance_policy",
        "3d929ec099b24e3c78cad02a41f3d221a56993506bb741250b8b0e15b97f461a07478949ccf25e412f6bc0806220df74",
    ),
    (
        "github_identities",
        "github_identities_select_policy",
        "fc5dcfb3dc832350b4156d7f61615dc2d780527262aa2c0ab060a2076089faa0e8403863146d0a398cace21727bedf89",
    ),
    (
        "github_identities",
        "github_identities_update_policy",
        "ee265a867d9dca14499f7b5db0e50e72b0e49e0e37b75fe8db0a40e2df7d50401341afaaab949c8b00f149f858e64ce2",
    ),
    (
        "github_installation_budgets",
        "github_installation_budgets_connection",
        "b932d7972b503030172f456bd4dbae05d9ed9d4c62cd7c7205a68908004159f7d3672a255fdcc4c13fe088e1fc66a8ef",
    ),
    (
        "github_installation_budgets",
        "github_installation_budgets_project_setup",
        "a0f0dee4180079bbaacfefda2069a7a101a4bfb19834e75187c008d7a48e1e193a18279b9a43834151a00adcb2f3b088",
    ),
    (
        "github_installation_candidates",
        "github_installation_candidates_discovery_actor",
        "efd89ee0eec65d4df2c91b0901af84e1b3fc908728519510af6ae76e44045d3157aa98722d807e2638e07510723110a1",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_actor",
        "c68918db41aa9a41b69372faf60f400000e9b0b4e4eef976cf0f384c3e27552e4b223cefa117a51eeb3bc1084ed22c4a",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_expired",
        "e8026be4b209518f76277fb9709b07b4323a1cd352486d01ffe6b60c69055529b3a19b09dad8149e72d2bc04802ab8cc",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_rotation_read",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_rotation_update",
        "ebd89eb2da5018e3bbdd824ffb7d54aecfcf8de4d9190d5db4f7fb79cc5e48362ac79f126b0c90e0ed77441a70a758fb",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_writer",
        "4714832ea42aadb7ae6abf67ab70cb2fe9e60e4c9ae3df36a583ff9c3fe3a0ad454bb3a955338c9e5254d1675bb256ba",
    ),
    (
        "github_installation_discoveries",
        "github_installation_discoveries_writer_update",
        "640b34b4f83b9390eee956b9a07cc015abdecda8fa66846d26ee05deebe9065fa216dee28e0d95c4fc83c7f16d9f46f9",
    ),
    (
        "github_installation_routes",
        "github_installation_routes_lifecycle",
        "5afc13f9e1af4f945f7d90ef80e31149ca3d5c7a945668eb998f6378424577438a94e66bf6f0e44bcf916bb80c0421fe",
    ),
    (
        "github_installation_routes",
        "github_installation_routes_owner_insert",
        "a9c663fc2ae8cff3400e4451708c0969dc4f1cc836d270b19b958f4faf89fadab26fe693908798d9a09e970634b09a2d",
    ),
    (
        "github_installation_routes",
        "github_installation_routes_verified",
        "6ed61abc03c52d306837fc95d7e10e89661a9a790ad93e082e214312c604fe4cf0b2f0ee45b9c4a065c72d49a693a5bc",
    ),
    (
        "github_lifecycle_deliveries",
        "github_lifecycle_deliveries_system",
        "a90a4f88df69971a2d21edace42ba1ecfffd8fb32d608c5893a519763dc7b176cfd5038faeea147780f629ac2d27df14",
    ),
    (
        "github_lifecycle_repository_removals",
        "github_lifecycle_repository_removals_system",
        "7942829a814bf759167032b5c130702287b5d8cf159dfee8f4b3010cd30b45cd3c0148badeb5a32bf33954a3931ddffe",
    ),
    (
        "github_permission_observations",
        "github_permission_observations_owner",
        "e12b931f3c4a31a7f036151e686ee7e113bfb6b9538eb5ecd8058b11ccb2630bcc8de3b035336b6f7815fc97ca2a4fe8",
    ),
    (
        "github_repositories",
        "github_repositories_owner",
        "5719ff62af1e03c4303a69090130fbf44c2ed170aa52c7be377548a1a989505561fc2090c6bddc59bdd9a97ab4629d49",
    ),
    (
        "github_repositories",
        "github_repositories_plane_work_read",
        "6f01bd9dce3618ac418fc77a7a404549fd6da929c9fd3e92f928676ee8a3cf5407f746650ea9f4f9f19e6e864eaf64b1",
    ),
    (
        "github_repositories",
        "github_repositories_project_configuration",
        "cf0b736e34673604b0368aaa00010a5b4b5532ed44c78ea08d69b79581d973e5e65107e65dc718b573437a1688563f76",
    ),
    (
        "github_repositories",
        "github_repositories_system_invalidate",
        "22c36d673d996931e8d6d772cef4730342319785905b2831ca933f6d85d8f6d7be0557a7a617779481ad0d94e8e25081",
    ),
    (
        "github_repositories",
        "github_repositories_system_read",
        "3f1b10b8f5cb9fd909453fca0b63a14574b1645185632800d8c3d26ac46ee87acb6cf9092df93ef24bd3d3bb7aa165b1",
    ),
    (
        "github_repository_selections",
        "github_repository_selections_owner",
        "716aaf146c56450b72bdd8cd90cc768899a4b8bde13377e303b1877703f5f328a9d4913015fad7b4210479254e61d9af",
    ),
    (
        "github_verified_emails",
        "github_verified_emails_delete_policy",
        "760a711aec4e0ef63950ff7a6ea7971fd38c431c50bfad4390990772315a4999e5af4b1c460814b7901cabfd9f4ecaee",
    ),
    (
        "github_verified_emails",
        "github_verified_emails_insert_policy",
        "f15e192e1212a822e61ca78d974bc95ad555331b78ba5f43723203087c325442309720fcd6c41bd35daac605511e4020",
    ),
    (
        "github_verified_emails",
        "github_verified_emails_owner_maintenance_policy",
        "51940b322a57cb0772425c097bc1627da89cf3c8c06f3628390c5435ff852e5156c522b75292528012afdb208f405d70",
    ),
    (
        "github_verified_emails",
        "github_verified_emails_select_policy",
        "a65cc3d67d8d3dcea033179d84ad88c588e1c2af03910e2cf159392f5174696de5797dfad35701023b187c30993bbe9f",
    ),
    (
        "oauth_authorization_attempts",
        "oauth_authorization_attempts_context_policy",
        "01f3e2b6429f42610eb0a6dbb59f3bc8efadcd1331de0d0018b25ee478d859d72d62e55fffe64c4a859e6a60b084d820",
    ),
    (
        "oauth_completion_results",
        "oauth_completion_results_context_policy",
        "01f3e2b6429f42610eb0a6dbb59f3bc8efadcd1331de0d0018b25ee478d859d72d62e55fffe64c4a859e6a60b084d820",
    ),
    (
        "oauth_rate_limit_buckets",
        "oauth_rate_limit_buckets_context_policy",
        "8141e1d9026e40392dc562b3bbf363a546e6e1515ed8ee5e581b185ef0b25f3334cf3da9f82a2b40a52d31bfe95efb54",
    ),
    (
        "organization_idempotency_records",
        "organization_idempotency_cleanup_lock_policy",
        "b8d8e93be3fffc2d768878da107be879609ce03443ef74682db1b208eadb75099a0619368f5eefc4888b3d76e7d1c416",
    ),
    (
        "organization_idempotency_records",
        "organization_idempotency_context_policy",
        "652ac47c6e2a35648787dd2a0c53ed27d514270e1e821ae461914a683b307ed2ce2b343896e073645acc26a36e13bf7b",
    ),
    (
        "organization_idempotency_records",
        "organization_idempotency_expired_delete_policy",
        "c6e36d09b270e6c94b9cd824d8f93bf537ca397e9f456d6ed84f384caf10c47e9671314d70972e23802508071c0121ed",
    ),
    (
        "organization_memberships",
        "organization_memberships_context_policy",
        "b6dbcfce063e523db7577a332c280df20081891fd4d98cb3437f404f52bc24a8d2b85fc8744469a7ef0e688ac5083026",
    ),
    (
        "organization_secrets",
        "organization_secrets_grant_read",
        "536343bfb7aa0ee5105fbd09cdee9cba2aea7e72994bb118b9bdbf1be041d624464b2b813edca907b0e6a5730ccac0ab",
    ),
    (
        "organization_secrets",
        "organization_secrets_manage",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "organizations",
        "organizations_context_policy",
        "dd79c9ee2b940bc50c7ad2b4ddc871a48e05a1f46c8cf6643f6eb4becd6f15caa24d9492b1710090e238c41c5dd023df",
    ),
    (
        "organizations",
        "organizations_github_lifecycle_lock",
        "bd21882a44560c902b8c79ff41cfd00c486d1499050550f71543e9ba136a7d318033c7b00711a763cb2b56e70326cd69",
    ),
    (
        "organizations",
        "organizations_github_lifecycle_read",
        "e76421008858dfa0da6e0d01a0a080ab6899d6e939ca68b2fcd3d0cce9c688030bf262eed6c7019f61c9908ba1bd733c",
    ),
    (
        "organizations",
        "organizations_plane_setup_lock",
        "f95992d2e449633d007815c8e89a5c067d28cbcf30b41e0a549a07b92526b1fe7ae1b1c3bb65aaa38bca0148ac626990",
    ),
    (
        "organizations",
        "organizations_plane_setup_read",
        "188a10ff1838b5ae5cbbb11ffc196c3e7a9faae72ff878d93caf89d4e26a04e1ecb42ed07763e3660e06a67990a9cddb",
    ),
    (
        "plane_connection_idempotency",
        "plane_connection_idempotency_owner",
        "d9a2bb0163bbfba0ccbf1e22778055e7c42e813732375eaa6df6a3bccf348f8aa2e57d0c4a8e10615bc83ce33c077a1b",
    ),
    (
        "plane_connection_limits",
        "plane_connection_limits_browser_refresh_read",
        "9020647940d5c3cc65cbeb50d6649e570c5522429337c4da9ac4668f95d9bb33bd344c00e255311025a97ca516eb4b75",
    ),
    (
        "plane_connection_limits",
        "plane_connection_limits_browser_refresh_update",
        "9020647940d5c3cc65cbeb50d6649e570c5522429337c4da9ac4668f95d9bb33bd344c00e255311025a97ca516eb4b75",
    ),
    (
        "plane_connection_limits",
        "plane_connection_limits_owner",
        "a478dbfdd83fb3060620e6717f72d8b8584d1ed29620f44dd73898bd4a232eaf8fe4c62cd6d7cda6e2f90c56f6e1195e",
    ),
    (
        "plane_connection_limits",
        "plane_connection_limits_plane_work",
        "2f249dd42d32e4c33f3f92a526bd5e201b7a43ebd8feb0fb40636c0d037d5d500fc194c811c33c05df66194e6f6b3b1f",
    ),
    (
        "plane_connection_limits",
        "plane_connection_limits_project_setup",
        "ee4b0c2875cd0a27586a35c3cd4da085a01aa73de31d1e6bafe62c04ea43def8f682c4e0f41e5b843dc165af561b59e3",
    ),
    (
        "plane_connection_observations",
        "plane_connection_observations_owner",
        "772b225363c1378dcb9108f8f7f2956ce4848dfb2b050f0c031bc628566ed4a95276e8248556a2ef45f4e9967712acd8",
    ),
    (
        "plane_connection_operations",
        "plane_connection_operations_owner",
        "3943b2bd23a553fe09fc3c191b9818b7a5794235753fce79ba5dc799fe826d599b203107b1ddac47b1a0bb3d9cbff967",
    ),
    (
        "plane_connection_operations",
        "plane_connection_operations_project_configuration",
        "70308284e8facf090f2979c1cba5a1bf4c90d764233112b01767b96ee568438b6656b7e65823532898d23fce813e4842",
    ),
    (
        "plane_connections",
        "plane_connections_browser_refresh",
        "dadebdcc7cf869a0854c6a91da7e9020a92e7cd90ea6d99fb94064afeb5ce88d20021408d25334972ef881bfca2104ab",
    ),
    (
        "plane_connections",
        "plane_connections_callback_lock",
        "54126259c29836db7138e5b6e737a3fb984530869874fa696cf419c1a12e00b2e4dc5bc0dc85ce0ddb86b866d42f6f14",
    ),
    (
        "plane_connections",
        "plane_connections_callback_read",
        "b5bd98598bf2e41ccdc5695b8a8ae346c3ca003cf371fe209b2f873582c51aa5bbebd7390a02454558634fb08ba05471",
    ),
    (
        "plane_connections",
        "plane_connections_effect_lock",
        "231407afa8cd9a634e13296d702a1035a2873b7c79dd482f8eeb4798f0ac9ea2297e1fa7e8683f580b7b9d25bbfbbb03",
    ),
    (
        "plane_connections",
        "plane_connections_effect_read",
        "0b23de0fae5873636155c307a37a878e031769d84f139381f57be207d5aa0e197d13a4e2e8f886857673aff017083252",
    ),
    (
        "plane_connections",
        "plane_connections_owner",
        "667f9e9989f74eac6d2db282842768b7ed7c60a45cf7f27ba37258841e687f0ac98a450254c4e058143182a0593991fb",
    ),
    (
        "plane_connections",
        "plane_connections_plane_work_lock",
        "1b5db0a2a683a16cb93ac4c0bb9a207f85248adb7deef1843fa0e316ed4d448d8c395774a6887c52480810325778d6a6",
    ),
    (
        "plane_connections",
        "plane_connections_plane_work_read",
        "2da904f6d110920a01ba4c4ccf40fb7381542ccb4096c0aba68ef80404fecacc8cb6cb4948e86561ff0602d377b6f72b",
    ),
    (
        "plane_connections",
        "plane_connections_project_configuration",
        "998cd34ffbb5576414b2c9b7d0969d167898578761a80e8f00f9d613c062eabc79e2a428dd59d757e37859a5068ce598",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_browser_refresh",
        "df95c57fb369d6fae3cbf53c5fe372419f4f743ad21f0b8851555aec3e1c410ef68174691eee7b9efd10009cdb18d663",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_envelope_fence",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_owner",
        "6cb3dc3b1636efd9a6e24d4b468e8974ae90f461ea502827063025805f5c08ef51da4ee2b757432cf988aceef8a2ffb6",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_plane_work",
        "42ee72125e4dd14e922233418171805cf4db70b423308faaa94b75ca721e3c80d3ec2837a3c4ca1d057b911db769a570",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_project_setup",
        "db0b4a50b880f266f1e756df6db1be30c549956be87905a1582bd80c44347aadbb79ba84e6b55b546ad5446f628c762f",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_rotation_read",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_rotation_update",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "plane_credential_versions",
        "plane_credential_versions_writer",
        "396093957e10d0b8f515277eb42ed8a5887e964e4411f709de2e00be9962902248ed701e9b9347a189dcdfc14add5df7",
    ),
    (
        "plane_discovered_projects",
        "plane_discovered_projects_owner",
        "c050e6bd8649150432cabd16ed6bfff7bc85a94b0dfe300ae48980459841bc25a7f720d9edd040d5453dd1f415de19e6",
    ),
    (
        "plane_discovered_projects",
        "plane_discovered_projects_project_configuration",
        "6663424e98081e632d14a0033de8773b44cb741e502132d9b2198f3f8c935365c996b66cf942479e57e962b542336264",
    ),
    (
        "plane_ingested_deliveries",
        "plane_ingested_deliveries_callback_accept",
        "31b4fa5882f97cd285579ba5d9135f906c918f67e5eb8b318526509955eb472c674207eb72b081c95d9a10cf4ee12346",
    ),
    (
        "plane_ingested_deliveries",
        "plane_ingested_deliveries_callback_append",
        "ad82aca33beec274e1b6aa0c7b2e0b48daa6eff8bd44700efcec9969f9f8326da6ae6f204fe333efe90fa365d66a4dcd",
    ),
    (
        "plane_ingested_deliveries",
        "plane_ingested_deliveries_callback_read",
        "97f553f1e5cd9c72e798746d9d0e5882df964f188f3a34ca8851366e9810a0a41bc708000063413bad2f701916203306",
    ),
    (
        "plane_ingested_deliveries",
        "plane_ingested_deliveries_work_read",
        "7bf3c0acf11f15cbfb20f6b24ce5e651b7d9bd31560eb049a7009bb223760061a664a54d21ecc66c3660f94aff2e5f51",
    ),
    (
        "plane_ingested_deliveries",
        "plane_ingested_deliveries_work_result",
        "635778e60f5ad437a2ec3d7d9143c8c98bc7f1e13fbb66788a5261ba237d0d0e3f62d9364f269ff1f26b9098bfd95b48",
    ),
    (
        "plane_ingestion_queue",
        "plane_ingestion_queue_admit",
        "57bf5a627c2babb98cd414d4c1f63786a1bb2721b72e3f1a8c5a54d224a1472fde1aabe1ecb2e492022a047ed85df7de",
    ),
    (
        "plane_ingestion_queue",
        "plane_ingestion_queue_dispatch",
        "8f6a392ded2c5c3f4ef3c7ca78ad64b0eb005f356b07a6666369b63e252811f7d049a3c4b1976940f26c0d7750a4f00f",
    ),
    (
        "plane_ingestion_queue",
        "plane_ingestion_queue_project_claim",
        "15581d4d8de1e13cc6df2d08549b387737c054cf83c42056a7392d8c796e8f2ff8264008e29927427f684e3fb100fad3",
    ),
    (
        "plane_ingestion_queue",
        "plane_ingestion_queue_work_read",
        "91081fbb4490cd1d91ab44842483142507c0f753069cf3a29f198092aa9a40e27ea975758492aefe1014d39c8c676243",
    ),
    (
        "plane_ingestion_queue",
        "plane_ingestion_queue_work_update",
        "91081fbb4490cd1d91ab44842483142507c0f753069cf3a29f198092aa9a40e27ea975758492aefe1014d39c8c676243",
    ),
    (
        "platform_idempotency_records",
        "platform_idempotency_cleanup_lock_policy",
        "b8d8e93be3fffc2d768878da107be879609ce03443ef74682db1b208eadb75099a0619368f5eefc4888b3d76e7d1c416",
    ),
    (
        "platform_idempotency_records",
        "platform_idempotency_context_policy",
        "5b0e4e432d0010150d9a187d3dc870c1784bb5edd7bb81436fb0aae3b10c896d08f0b6d69c670b0456daa48592ed8c2d",
    ),
    (
        "platform_idempotency_records",
        "platform_idempotency_expired_delete_policy",
        "c6e36d09b270e6c94b9cd824d8f93bf537ca397e9f456d6ed84f384caf10c47e9671314d70972e23802508071c0121ed",
    ),
    (
        "project_creation_idempotency",
        "project_creation_idempotency_owner",
        "37a5d2d957219d5a982f502b6cf3c3c03def4bf5a48a1da6f81af3a1557fe153afcba822363dace7a746b7add488115f",
    ),
    (
        "project_lifecycle_records",
        "project_lifecycle_records_configuration",
        "7fe139dc67c6af9e213f22555fb817ba01bd38c70117a37960409e6a4287b98085fa67a3bac781bf41826501459d1912",
    ),
    (
        "project_provider_mappings",
        "project_provider_mappings_browser_refresh",
        "796e44a62c4265bdcc8e319dce632c3c187cda90bda4d88a51c83c65e3f7a66936bf43c566f5e4b58d51f17dd726d643",
    ),
    (
        "project_provider_mappings",
        "project_provider_mappings_configuration",
        "7686ff7952b81775aaa9c11dad912519fe82f8d35bde2593217ae98d35f34c47a690fbe995f2545d4361d956552db184",
    ),
    (
        "project_provider_mappings",
        "project_provider_mappings_plane_setup_read",
        "8e3dfdfbed80332912b8bc3b1d011a3c762cde5d36f9d411ab64a100e57e86d768c5bd4049303067c7bc938172ee66fd",
    ),
    (
        "project_provider_mappings",
        "project_provider_mappings_plane_work_read",
        "30f73a21c5fdddc5ebc213fd621817f8b8bd7d48410897c942f7ce5e40e4d10c3d84c425c7e1db8072855f57f29d69e5",
    ),
    (
        "project_provider_mappings",
        "project_provider_mappings_task_transition_read",
        "a22c5c3573f419bf8346428cffb4c57b8be442290f41989afbf241e9369b1a93570f3c7d9641a8b7d3d5587ba9158988",
    ),
    (
        "project_role_assignments",
        "project_role_assignments_context_policy",
        "89e84c0480086b54f6a52e1718aa29b1b1b0621bf65c73dce237c23a7c06a30b4fbf489686b078296838f38c5860af51",
    ),
    (
        "project_role_assignments",
        "project_roles_deletion_fence",
        "712b3984a19f952e53ab5322894df941ec193f9c490a1472b5e5bcd71b5a883433422cd476fab0c0e59361da2c7abd55",
    ),
    (
        "project_secret_grants",
        "project_secret_grants_manage",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "project_secret_grants",
        "project_secret_grants_read",
        "9bf4beaca3f4c269d5a8ce1ed0cc757167a3ce730b3cb462f8d422db510e43986d4189fcec672f5813c617670af458aa",
    ),
    (
        "project_settings_heads",
        "project_settings_heads_configuration",
        "c330bd6997ef33caf08aab3d3ce1f4c17454f3bb81437aa6927a858204dd41e3206422220d72255cbfa234940c353170",
    ),
    (
        "project_settings_heads",
        "project_settings_heads_workflow_read",
        "7418e025c6720167210006453eabf67a7cf39a050153f7f38c2a5ba9907754a8f1ff59d4bce3ed6dfd16d21d589ceb8f",
    ),
    (
        "project_settings_revisions",
        "project_settings_revisions_browser_refresh",
        "7f7c4a01bdc2a20dc6b89aee88d0cd208671da5d360b718c4c05564f3d4acc3984d47b39010dbf5da828c257307176c8",
    ),
    (
        "project_settings_revisions",
        "project_settings_revisions_configuration",
        "6a22968e028dc6e77ca34d72b6e0307f6664ead579184b95470355858ebe1b169925f34c4ec4d6e7dd7c64e4f34cd0dd",
    ),
    (
        "project_settings_revisions",
        "project_settings_revisions_merge_task_read",
        "b6095b5a7ee332717c78bba12a87e4a2749c072dc7b515b566bf2422f8aac3fd60aa4c5fb17daba793d5b46aa49b0c58",
    ),
    (
        "project_settings_revisions",
        "project_settings_revisions_plane_work_read",
        "aabedd83a1301d0d71ce5334b8d0727078f9aaf9ad5d807eb4d1300840f6566fd3f4efabf89ca0968b94527b448c1dec",
    ),
    (
        "project_setup_idempotency",
        "project_setup_idempotency_configuration",
        "0b142b9f1ebb11436731974fdfaea9b8ec7f0332ed3baf677e09a310248186dea9fb0a0b97b103376b6b0b7e961a6655",
    ),
    (
        "project_setup_idempotency",
        "project_setup_idempotency_expired",
        "e8026be4b209518f76277fb9709b07b4323a1cd352486d01ffe6b60c69055529b3a19b09dad8149e72d2bc04802ab8cc",
    ),
    (
        "project_setup_label_coordination",
        "project_setup_label_coordination_selected_resource",
        "a94c66f65e312441cd1531d6b777250c919a55c34fdd2739a2a4eb80aebcc84add13e8fe2a027cabcc805dc0e690a0e8",
    ),
    (
        "project_setup_label_intents",
        "project_setup_label_intents_configuration",
        "9ec1cd668877f08a783a03e76220b969a79e1293319a5a393f330b5526ef3aafaa5498e715fd85c3d2927131f6c25baa",
    ),
    (
        "project_setup_label_results",
        "project_setup_label_results_configuration",
        "f8764348554a3a309d90656458a95a659d9594c2d66f896d1d58bc8ad78ec3bb95037193b57ec46d1c6c3f3daad43ad3",
    ),
    (
        "project_setup_observations",
        "project_setup_observations_browser_refresh",
        "ce103f83c6811aa2ca2c7d7d4496a915bf047da5e616ce566985dd32b1c05d17589048c30ce414032e8f3e8c583197a0",
    ),
    (
        "project_setup_observations",
        "project_setup_observations_configuration",
        "1f831abfffe26b626fe423635c5d985eaccbf8539be82654f844f9ec46753af3b5f1fbd8d40bc73fb5a8661f574e9e36",
    ),
    (
        "project_setup_observations",
        "project_setup_observations_plane_work_read",
        "318de640688c711937db97f6f3870475746167ac576b1a691696cb686983402fd17bb48cfd2aa57ae7f63845a324c26b",
    ),
    (
        "project_setup_operations",
        "project_setup_operations_browser_refresh",
        "26fe0aa20f1eb702c773c96105cd397828af5a1668bc80d00d689116d9ef7db1eb5b740d57ee99cb75f07fe0e60467ca",
    ),
    (
        "project_setup_operations",
        "project_setup_operations_configuration",
        "1f99b220093704ff854f49c4eb4436fd2b465619e7952f530b7f0b549e581c852f9ee0757c3f0745e49e44dbce5935b6",
    ),
    (
        "project_setup_operations",
        "project_setup_operations_plane_work_read",
        "982262c5190f448b2ddb8d81511c43c4f0307abf11569ae7124cbb6e1ee05e0663ac25c62218a1e444a5b18c4a4de00d",
    ),
    (
        "project_setup_provider_leases",
        "project_setup_provider_leases_selected_resource",
        "b7bf965c6c804f43f205bdac16d677d56b84a44b2901f2ae245a8ce651721db41355cdacafb8b055c9b21bda7d964a66",
    ),
    (
        "project_task_git_bindings",
        "project_task_git_bindings_invalidate",
        "fe69896b46d42d9288366479562b50e16ca50be633c8d056c36d5fce232bbaacc84a41bb337ee32bda26a5bf050ffbe2",
    ),
    (
        "project_task_git_bindings",
        "project_task_git_bindings_read",
        "e922c22ff9cdca387947111b8e0972dace010a3ebb0ee8ffb5ad030550e4d6e634bf58326a1a3547ab9468ef6cfd2865",
    ),
    (
        "project_task_git_bindings",
        "project_task_git_bindings_record",
        "50c54e96baa8a4802d671ba47d60f1131445ffc4752eb41a7ef977978acbe90aea8b2ea6b3886662f125f743c00d7aee",
    ),
    (
        "project_task_git_bindings",
        "project_task_git_bindings_replace",
        "8a328fb741adef4dff5300f10f99b49e9867b3aec2207008b7f8dbf10cd9c0e8df805ea186901e39b326b02190046445",
    ),
    (
        "project_webhook_receipts",
        "project_webhook_receipts_authenticated",
        "6faf26f01e4a159567fdab3e260a51032bb5c295d06d53f57fec2d4270b8514997ed4ca38c3f162a3d350776f23858ce",
    ),
    (
        "project_webhook_receipts",
        "project_webhook_receipts_browser_refresh",
        "7edf1e769a02a4c8ce33e7e50c303ba592e38b874bad2fef0aff0217e21a11394f758cf7141fa514feae8fb12d760aba",
    ),
    (
        "project_webhook_receipts",
        "project_webhook_receipts_callback_read",
        "0d7647ea4dd380c2d8b79d0f961812a6191cc5e1d0fc7e920bbc9b90e568de1fa4dfaa58955537ceb64110b51baa785a",
    ),
    (
        "project_webhook_receipts",
        "project_webhook_receipts_configuration",
        "1c18e01c0a6be6068f1fda697248acd764bf699947496dab58c17fc06d979635ffd84225bf5cf329d127822bc0dbf896",
    ),
    (
        "project_webhook_receipts",
        "project_webhook_receipts_plane_work_read",
        "cfeb7783cf4d85a86f39af30c972fcde1465a59b1bdf086e777cc2c664cffe40abb5f27422117bd8bc20bc7497425dee",
    ),
    (
        "project_webhook_routes",
        "project_webhook_routes_configuration",
        "53ac198f952720378e426b896d26c689bf260f8d4f0194e7b7404d34bbbc737edb2eac3475b94c8dc074661fefe2a729",
    ),
    (
        "project_webhook_routes",
        "project_webhook_routes_lookup",
        "688623129fc7d596e9893996b7af283fbfda573d81d88ed652b1386d8ca9550dcb7771320349d881a018b2c449acdceb",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_configuration",
        "488a5b0eacbd6d11ffbe37e18b01302b9448a7e9d93702e889f99744ac6d79a351d3617a5c349c28b6aabdc650d7d94b",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_envelope_fence",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_plane_setup_read",
        "33b151f4c8038e94f33d21984c40a8413479207112db125a9090cda2234c05d116640a1e17a2bebb75bfc3753bc700cd",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_rotation_read",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_rotation_update",
        "299456573017794ec4ea2a047809555196847783f20560af007f612008a35781df59546dd31822e2f00ee7ef42c1fdb8",
    ),
    (
        "project_webhook_versions",
        "project_webhook_versions_writer",
        "2fc463420c59ad733033b42a97727e88c0e67ed26fecede22906db5a9474fb43ec95c5736420ce5c270547a514379679",
    ),
    (
        "project_webhooks",
        "project_webhooks_browser_refresh",
        "fa995deb789563c27124cae2b7c6ded95296363b475dc9f09be995a20e4396272a7b5505e624514459d610bad0e57ef8",
    ),
    (
        "project_webhooks",
        "project_webhooks_configuration",
        "c84f389d12bb5c8f97b0fa763f32d118e310c85aeb0445471841b022370de3492efafa050ca190deb6e79ee0198b091a",
    ),
    (
        "project_webhooks",
        "project_webhooks_plane_setup_read",
        "7d49acdc9591fe83342a56cbfec1b6ffd27a61bd6fc12d6a912e26e31b36dd738880b4f12c38552e8e97366e26603cc7",
    ),
    (
        "project_webhooks",
        "project_webhooks_plane_work_read",
        "8680271f777c376eebb2da4d56625bd242514583d9348797a54d6ff010c46eeaf3598779519f3e0503c0f9fc82cc2972",
    ),
    (
        "projects",
        "projects_configure",
        "d68866da2852b4673711b5520074437af10ced8567fd4a6b6f7e1700bb51bca161abec94f1b8a932a0391691d971d0a8",
    ),
    (
        "projects",
        "projects_context_policy",
        "53165fceb24c1d9423dafa2901447c48af21843fce2483fbb83cb797c4bf953bd7ee6d427db06ce158ab102d2d729a49",
    ),
    (
        "projects",
        "projects_create",
        "6c8e01b680e0e95b1fba20ad28d25c8d61f4465c99166b90f68f31f6640d3538b2f5f948a0f7ee0667e29e84216fadcb",
    ),
    (
        "projects",
        "projects_deletion_fence",
        "8b59cb1c62e42262bfe98a9299c5f9d9bd073155266add0b7120221ad5e06cac3dfa274538041b44bbfad9ba1c52f2de",
    ),
    (
        "projects",
        "projects_plane_setup_lock",
        "be307531f5bdb442478533c2c92032541dca66bbc12ec680fc2d122655c4db18923d08b779bbdea20b2e31e7d34fae93",
    ),
    (
        "projects",
        "projects_plane_setup_read",
        "0870da784a9f0f88caf1cfdffb52f19d2c90bde14c938631d63140103c4ae820c43d9efae824b36ca6c6fb78b833b14a",
    ),
    (
        "projects",
        "projects_plane_work_lock",
        "7e0a5a2b30ef9f99f47f913909127320475d10b97d8d58074cf45d818770c1872e0ac6b57d07f774b439e956222d1c28",
    ),
    (
        "projects",
        "projects_task_transition_lock",
        "e6058036d7655099687cb51129ac8749a08827d62a2dd3e275762dbf7fa708dbd16be5b780801ccbf68b576894a7c596",
    ),
    (
        "projects",
        "projects_workflow_lock",
        "087511b5c07b2deac265146c3dcee72703a31fe58d689e7758a41b4a1914c74b94c9c046fe9e5cd473a6a6bf4fecd94d",
    ),
    (
        "provider_delivery_identities",
        "provider_delivery_identities_append",
        "bbae65441ab5c4660e96eee73be55e320daf983bf6270235ddcd3bc012f045d300b12c0680e748428b60b2aa7786f7f1",
    ),
    (
        "provider_delivery_identities",
        "provider_delivery_identities_plane_callback",
        "5783c121f6dd8abbf983a97490660324d0836390b81f5abc0cecfcb54bb951f7784c7922f53911606d43f307ea80a784",
    ),
    (
        "provider_effect_attempts",
        "provider_effect_attempts_append",
        "c3c5d1ec64fe5eb340c2b1346def6c9a4df3f8abf3c6d4ea9f1fc57a1f064a6bf845cbdeba0a096b5dddda035235f6af",
    ),
    (
        "provider_effect_attempts",
        "provider_effect_attempts_work_read",
        "3874815bf34580a6175c8b8c2fede2f4665da5f2d162d9db343d101f4ea3392c11dbccb7d2279cde2f1eae0f59f01c28",
    ),
    (
        "provider_effect_dispatch",
        "provider_effect_dispatch_due_read",
        "b0554b554df0261d8c4ca3810f36f15feb9cf9463f0d739382c39f4d2d79c032ec8cb052b3feb6f6ece7c8ea7fe9f3a1",
    ),
    (
        "provider_effect_dispatch",
        "provider_effect_dispatch_issue",
        "6a8c87a8092eb5cc741fa7a76fd87f8ac91f1592e5c42d4e071a15c38f51412abf68f1ac57d1e8dca1da206d97e403be",
    ),
    (
        "provider_effect_dispatch",
        "provider_effect_dispatch_update",
        "11f507c39c8c774ddb321b3d861c0f89ce5694a7e746c92b621c4d173d050620439d58087c5f038d148b41e6b11fc284",
    ),
    (
        "provider_effect_dispatch",
        "provider_effect_dispatch_work_read",
        "8bde3c958ac2ee83ffd0554989dda99984cb14f6e8ad8a7b37ca015fcf06435995ad296bfaee01c1199d4f65d08dafaf",
    ),
    (
        "provider_effects",
        "provider_effects_issue",
        "6e2dd297ce333dc4149fd7ec52e6788d398e9215e940047bc54b5f425f4eee75f0320448c111c23d70c4f79bbc3b0dbb",
    ),
    (
        "provider_effects",
        "provider_effects_reconcile_page",
        "7b566b24704b9a9592fc6ba90622e6f9ca8946bc2c936f635f50fc766484233742a0520d32f1287d437802c6167f7b8e",
    ),
    (
        "provider_effects",
        "provider_effects_update",
        "e740d3e9ab2cdf6a9eba102b3bfa3d5c47b6884c0ea9c1c6e9c6f24c8033d746215e1a6dd62041a27a628816e48c6f7c",
    ),
    (
        "provider_effects",
        "provider_effects_work",
        "a275b755b34b4d2c65f3b3cd88fdf922a6b3667c7f06ba2954276070bcf6b4bd6ec016e3731d3df5a5fa184cf402b8ea",
    ),
    (
        "provider_reconciliation",
        "provider_reconciliation_issue",
        "5638fe133c96dc068564957d99b19f2b23fb09d3963dbd56a04e1dfd3bd15c462d86405a5819694c7a0843ebfe316230",
    ),
    (
        "provider_reconciliation",
        "provider_reconciliation_issue_read",
        "1b1fa8cfd3a6705e92668c2fe6609075a9985a09f7d147197f87722f3a12c297bf88e762c748c2ae6d2a41611e042270",
    ),
    (
        "provider_reconciliation",
        "provider_reconciliation_read",
        "35b89ca198bf30e7a4c183bcf07f7d13f9cd5bdd7c194be351a54bef35883b2db4976cf487aebf968a5b64b923205cec",
    ),
    (
        "provider_reconciliation",
        "provider_reconciliation_update",
        "35b89ca198bf30e7a4c183bcf07f7d13f9cd5bdd7c194be351a54bef35883b2db4976cf487aebf968a5b64b923205cec",
    ),
    (
        "provider_reconciliation_dispatch",
        "provider_reconciliation_dispatch_due",
        "c5d97dea8328ab883faaa20d69f902e54699a5806fa23f8980fc66c2ee4a79866746ea93df295d69cf2da71b2f8559ae",
    ),
    (
        "provider_reconciliation_dispatch",
        "provider_reconciliation_dispatch_issue",
        "f42a9a97c323c70496791beaa35d905f64d62ec04a7c5d9ab3057fcede32fee7d57427acc003c2fe52d254d868416174",
    ),
    (
        "provider_reconciliation_dispatch",
        "provider_reconciliation_dispatch_read",
        "0542a2324d4d9f39bfb807f7e14f9f4fd22d72b03ef0997feb1450442b0ee449fffe83989e62159c21511c94047f279b",
    ),
    (
        "provider_reconciliation_dispatch",
        "provider_reconciliation_dispatch_update",
        "00e369642cb5c8c84576f1290eb0ced28504adb057fd7a6b82c7d07aa0d3a0a4e4d9b768c8552b0556881ff97529a4c4",
    ),
    (
        "secret_oci_check_targets",
        "secret_oci_check_targets_owner",
        "fedbf307aefd0abcf7b9f40fd60046693912c07abe2d6f025bd8c60a8230cd7a3558702181ef44b9947d583ab2111b10",
    ),
    (
        "secret_oci_check_targets",
        "secret_oci_check_targets_read",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "secret_value_envelopes",
        "secret_value_envelopes_execution",
        "30072cdeb8b834d54def4755c3a74835d1bbbbbec69a6fccade0166925f5641afaeef8a23309a5522f7737fe9a3e404e",
    ),
    (
        "secret_value_envelopes",
        "secret_value_envelopes_insert",
        "ac466256917bba9fed72ba9bc2ac7ac1ecc638f74a272b4ad2870700429de0d88b532e6e9327026bd85e8592847c049a",
    ),
    (
        "secret_value_envelopes",
        "secret_value_envelopes_oci_check",
        "f8b40b879f602f5e58a8092ab314a76615b12bdb1a1a01d963c72f5e41b462de94936e5aca9bce97a0961a149b9ffbfd",
    ),
    (
        "secret_value_envelopes",
        "secret_value_envelopes_rotation_read",
        "9427a34c8104eba5b5bb770a758600515aabd920ded59de5008d04afea82de302499dded2e74047b17259e660b8b189f",
    ),
    (
        "secret_value_envelopes",
        "secret_value_envelopes_rotation_write",
        "9427a34c8104eba5b5bb770a758600515aabd920ded59de5008d04afea82de302499dded2e74047b17259e660b8b189f",
    ),
    (
        "secret_value_versions",
        "secret_value_versions_grant_read",
        "26c32c2fe045c393073bc296ba5ab36743f57f3390525df40ad7cbdb2128a2c2547d0019d535e2bba108d766bd4be49c",
    ),
    (
        "secret_value_versions",
        "secret_value_versions_manage",
        "ec9c413ed0e9672461f6e7b98ec5d1d97893ea8db0b3b883da746ecb8a2000bc5f6ba69e95ddbcf304a020a778ee278a",
    ),
    (
        "sessions",
        "sessions_browser_refresh",
        "5b665ad7414fdb88ec21c573a3c27ad936a461757c1f6faac03117f27513f716446b8e6998711b1f8ee67408f3ace56f",
    ),
    (
        "sessions",
        "sessions_context_policy",
        "4b6433325bb09c1ad00a1cd21ed9af0547657cf7e7bc43e811e8acd3511e6e34e1ccdebb18141078e46351a9522602be",
    ),
    (
        "sessions",
        "sessions_expired_delete_policy",
        "ac1dae9bbde825025da80d584daed7d16736f9af015d192df9bb452aab94779bb6cf224b6a16bd5d1441be35aeb0aa73",
    ),
    (
        "sessions",
        "sessions_owner_maintenance_policy",
        "27bf2ae093da5c8ca9e5db28cfeef1b0a7b9fd87e3b52fc399b70b65712c467d25476617ea7b41a57732369fa42b55f9",
    ),
    (
        "settings_secret_context",
        "settings_secret_context_configuration",
        "f700daf9b5240a22ecacbb77bea8d21c15b3b9f1016f63ea2aa20d239c9862cd79036be993a11f7df4b97c58aeefb76c",
    ),
    (
        "settings_secret_context",
        "settings_secret_context_manager",
        "312df899fedb143eb9dbe0cc0dd22b11bb023f3718e9ee2109114ac719467034f309fd3a922986537e2282c217b6d793",
    ),
    (
        "settings_secret_references",
        "settings_secret_references_configuration",
        "c6cf4998249a2f7b8cb867a6a4852226b7be8ce0f7d0b8aa45e0073be1976babc6ae53c23625575cf7eb8869eeda43d9",
    ),
    (
        "settings_secret_references",
        "settings_secret_references_manager",
        "312df899fedb143eb9dbe0cc0dd22b11bb023f3718e9ee2109114ac719467034f309fd3a922986537e2282c217b6d793",
    ),
    (
        "task_commands",
        "task_commands_append",
        "870154f266a160b365810fae9c78f77111a1dc9b23431c6e50a4b86981c4f12865ffc9e95864e665b4bdf488d4fb78af",
    ),
    (
        "task_commands",
        "task_commands_read",
        "0b5a5bf9d8dcbc59c2ee4f66bf19d757828db41a1fa32b6e01c905f9aa504500421cd12226f9738e8952a69a5182737d",
    ),
    (
        "task_deliveries",
        "task_deliveries_append",
        "aac6e0ed8e9caead96ac473dcbb881b5d586496d31b2bdcfef974daf95802ff3b7e58bc6f5dad3167d73241ea0e7fd3b",
    ),
    (
        "task_deliveries",
        "task_deliveries_plane_callback_append",
        "cf1814c0b82e200a27da14e11fefd9a24e99effe6ebccedf38ec0f81015c8a0eba92258498e61cba5de641d28df3d55d",
    ),
    (
        "task_deliveries",
        "task_deliveries_plane_callback_read",
        "b27ed7416feb17dc1dd40dcdfe06e396e2a811b4b4fd9cae15c0d151704d345871da490a9993bf48678fe69d56e09df5",
    ),
    (
        "task_deliveries",
        "task_deliveries_read",
        "b75efef5a62b0f19024dad25a913998363e8f3f1739a401f32d01e6dabb7da4a15e85dcff37acfc497ed2c0821ff4e98",
    ),
    (
        "task_events",
        "task_events_append",
        "f6abb4a8b16654d8a296b7e2d064d0f10140b6d958c82854564548c1dea7a0cf557f21019ccd02ef6a0d5e238e67c057",
    ),
    (
        "task_events",
        "task_events_read",
        "72542637a812fd7425c722e0bf34b3684777fc3f2b4bddb2cb0800cef17a6a18b99152a88bdda16a17a68c9a72fbfba6",
    ),
    (
        "task_git_observations",
        "task_git_observations_workflow",
        "7b76812bf7a8e999656b60378a25d35db4c0ce6442af599000668204eb5a4328be2bb1645ccd1512c9c3335529f53c24",
    ),
    (
        "task_job_dispatch",
        "task_job_dispatch_due_read",
        "91a52223084399a8f96b11fdb3cc76d1d582cb12b046c4a85657eb1d6958a3134187cd38dc5b0886b7203a7c6960d118",
    ),
    (
        "task_job_dispatch",
        "task_job_dispatch_enqueue",
        "1056626556183ba144295983b7244820a069bebaf6252d5b049c59a07832c43227c399e18273ea0521ff72f71034b207",
    ),
    (
        "task_job_dispatch",
        "task_job_dispatch_update",
        "725a5ff46709528f992ecdc2309b4e315bcb3a12ad388246989899981edb3ed7677da31ebf81669ad807350a1d020562",
    ),
    (
        "task_job_dispatch",
        "task_job_dispatch_work_read",
        "7ca33a32a1e728c967e72f62aa201eded74fd98f3c571e1c5f6a5168ded9ad096044daafb797c15cf13ff4de61cf0e24",
    ),
    (
        "task_jobs",
        "task_jobs_enqueue",
        "5a247ac26b214563c0b897fda7cebf7f8493db0d79624d8f9348670a56db8ee53be970082bc57215a03bae5a105fd9e7",
    ),
    (
        "task_jobs",
        "task_jobs_read",
        "4bec54a6e938bcdca199567105fc4717017fc1caae90831fe857220cadfe3d82434ba232270bf7f1823cb73e3bcd25a1",
    ),
    (
        "task_jobs",
        "task_jobs_retained_read",
        "76342118a5aa2298d781c9cd1097031d851dda9936e725a42dc039ad7d8ff542514c49c2cff55b15313a755a336e47b5",
    ),
    (
        "task_jobs",
        "task_jobs_retained_update",
        "76342118a5aa2298d781c9cd1097031d851dda9936e725a42dc039ad7d8ff542514c49c2cff55b15313a755a336e47b5",
    ),
    (
        "task_sync_health",
        "task_sync_health_issue",
        "3c224fc56204c83b529a2acee0734b9ad494bf4aa167408248f92a503aacd8b9fc3a07c1f04ec25ffa8aafb6ccd24ece",
    ),
    (
        "task_sync_health",
        "task_sync_health_read",
        "d898c212fc1a54cbe470d05f4e5eced063cca4bd36cb1de22be5a3821079692cf88fc69b725637fa611f31ddfe5809b7",
    ),
    (
        "task_sync_health",
        "task_sync_health_update",
        "58694b3794095abf616980bf2c34dace0c89de65667d9e23a69bade0d65fead127b09192f2039ba04867a4d5b7a1a66c",
    ),
    (
        "task_transition_intents",
        "task_transition_intents_workflow",
        "bb3fdadb88b586c9e23e7ec6708d7d52e64971af89c0bcf0a5d23c45fda103fc22bdcd085cfd1bcaf2a9515ce31318de",
    ),
    (
        "tasks",
        "tasks_append",
        "751d1779db7d82287878243532ce10c8a57438b5fd8a13eb229bbc40d583b4b029f465f38b7cca73292dc533aec620e3",
    ),
    (
        "tasks",
        "tasks_mutate",
        "1d21736ffc8343cea66bf0c3143d3fa63339d427ca29bcfbd9b77e0ee09475c28cbb9d14ca18e52900099b2ff24e2373",
    ),
    (
        "tasks",
        "tasks_read",
        "9356f0e01e909b87c7d8004712973bb5bf285c25f91b56d996e6652caf1bd8af0acc5038a212ac0deaad7d0775ee1a77",
    ),
    (
        "users",
        "users_identity_insert_policy",
        "f15e192e1212a822e61ca78d974bc95ad555331b78ba5f43723203087c325442309720fcd6c41bd35daac605511e4020",
    ),
    (
        "users",
        "users_owner_maintenance_policy",
        "257c8766848ea7f6a8145963aa4b42e443f846f06a032b0b5c0fe667c8bad0052a29c6585b6e2e2c11113f69cc522054",
    ),
    (
        "users",
        "users_platform_update_policy",
        "fdc848026df78e4d8936988e5b6da2368f29f7bc6cfa8f179b594b0f7316e4c73f87baa7096fe3f112f8b8f7f989aa09",
    ),
    (
        "users",
        "users_select_policy",
        "bbfc366f3793509ec53c893f6c420e9929fc522f6b15a06d3dcdfbaab79d5a3519e9695d78bf3d7e214b1dfe703c584e",
    ),
    (
        "users",
        "users_serialization_lock_policy",
        "438103797f11257d3f1dea0b85b456688dbf0bfe931fcdbe76b28e0ad9857af7a93b986e9ef67c08bc90dc210e5c3628",
    ),
];

/// SHA-384 over PostgreSQL's canonical `pg_get_functiondef` rendering. The
/// signature and catalog attributes are checked independently.
const EXPECTED_ROUTINE_DEFINITION_DIGESTS: &[(&str, &str)] = &[
    (
        "can_access_organization(organization_id uuid)",
        "6e48521e56847092277a16d77f289694b2131ee49677e4bbc6ca9fcc6194f25e43f03a5a101e58bb75d399d6255d4fe5",
    ),
    (
        "context_bootstrap_operation()",
        "7d70f2af1e02cc1f00d25a99eaecd88576d096303432945f361109b0c59fad2a3cdfe51452567c0d3e18affeb3721605",
    ),
    (
        "context_can_access_user(target_user_id uuid)",
        "e6594f88aebd3d45b7e696788ab99d7f0af420b1a43c817927e05af42f7065bdd8e2fc877c270a18c420786e4ac94064",
    ),
    (
        "context_is_valid()",
        "0edcf6a1e978048a00aa283f330392a95892ea4fd7d03a1a3fda31f4c6a1241a2516d0626c0fe1a94d9e21b16a02ed8d",
    ),
    (
        "context_organization_id()",
        "252746f3ac410f4a56bae18f4d7d57a34c358fd90efef580ce8a96483537eef382413eb337d02414ce4adaef69ec2fb0",
    ),
    (
        "context_user_id()",
        "80106ab700d64f03ecfff8a28c845809efbee6ee520063c4d20889fe7bd8122a46e3b794af4e15c59becdb62a6a67070",
    ),
    (
        "context_user_is_active()",
        "2137adad499a1ccd649c9f78ebf9d92070c42c0094599c482eea38659f5233e63fcc0a4f2a59a3cb19c9e8f2184b11bf",
    ),
    (
        "current_user_has_project_access(target_organization_id uuid, target_project_id uuid)",
        "125a70389b2f479ecbea42285843c9c5e49ced748223c92cd5ee368f40dd045a0005f3a55a1315846543f688871e9365",
    ),
    (
        "current_user_is_member(target_organization_id uuid)",
        "2eeca4eaed8b7a55356ddd705c15d715cff956d0db4253958d6a94ae1ff3548e9d1fc4c355477ea87de997fdf9c020fb",
    ),
    (
        "current_user_is_owner(target_organization_id uuid)",
        "dce55775bc67a991280c74f49e379cb5c2d18370e55d7a8afc3655ba956ced68eb0527b3582082e5562e49df0dd615d0",
    ),
    (
        "try_uuid_v7(value text)",
        "cde04fe3d31257a5f008616d910adc0fc2848508d15a81106fe7405c6ac42ee3f6fb51c8fb642b851e246572cf5e63dd",
    ),
];

pub(crate) struct VerifiedIdentity {
    pub(crate) role: String,
}

pub(crate) enum ExpectedIdentity<'a> {
    Exact(&'a str),
    DifferentFromCurrent,
}

pub(crate) async fn verify_server_and_session(
    connection: &mut PgConnection,
) -> Result<VerifiedIdentity, PersistenceError> {
    let row = sqlx::query(
        "SELECT current_setting('server_version_num'), current_setting('TimeZone'), \
         current_setting('search_path'), current_setting('row_security'), \
         current_user::text, session_user::text",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    let version = row
        .try_get::<String, _>(0)
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .ok_or_else(|| PersistenceError::new(PersistenceErrorKind::UnsupportedServer))?;
    if !(MIN_POSTGRES_VERSION_NUM..MAX_POSTGRES_VERSION_NUM_EXCLUSIVE).contains(&version) {
        return Err(PersistenceError::new(
            PersistenceErrorKind::UnsupportedServer,
        ));
    }

    let timezone: String = row
        .try_get(1)
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    let search_path: String = row
        .try_get(2)
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    let row_security: String = row
        .try_get(3)
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    let role: String = row
        .try_get(4)
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    let session_role: String = row
        .try_get(5)
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    if timezone != "UTC"
        || search_path.replace(' ', "") != "pg_catalog,linex"
        || row_security != "on"
        || role != session_role
    {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    Ok(VerifiedIdentity { role })
}

async fn verify_login_attributes(
    connection: &mut PgConnection,
    require_inherit: bool,
) -> Result<VerifiedIdentity, PersistenceError> {
    let identity = verify_server_and_session(connection).await?;
    let attributes = sqlx::query_as::<_, (bool, bool, bool, bool, bool, bool, bool)>(
        "SELECT rolcanlogin, rolsuper, rolcreatedb, rolcreaterole, rolreplication, \
         rolbypassrls, rolinherit FROM pg_catalog.pg_roles WHERE rolname = current_user",
    )
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?
    .ok_or_else(|| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    let (can_login, superuser, create_db, create_role, replication, bypass_rls, inherit) =
        attributes;
    if !can_login
        || superuser
        || create_db
        || create_role
        || replication
        || bypass_rls
        || (require_inherit && !inherit)
    {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }
    Ok(identity)
}

pub(crate) async fn verify_migration_role(
    connection: &mut PgConnection,
) -> Result<VerifiedIdentity, PersistenceError> {
    let identity = verify_login_attributes(connection, false).await?;
    let memberships: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_catalog.pg_auth_members \
         WHERE member = (SELECT oid FROM pg_catalog.pg_roles WHERE rolname = current_user) \
            OR roleid = (SELECT oid FROM pg_catalog.pg_roles WHERE rolname = current_user)",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    if memberships != 0 {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }
    let database_safe: bool = sqlx::query_scalar(
        "SELECT pg_catalog.pg_get_userbyid(database.datdba) <> current_user \
         AND pg_catalog.pg_get_userbyid(database.datdba) <> 'linex_runtime' \
         AND pg_catalog.has_database_privilege(current_user, current_database(), 'CONNECT') \
         AND pg_catalog.has_database_privilege(current_user, current_database(), 'CREATE') \
         AND NOT pg_catalog.has_database_privilege(current_user, current_database(), 'TEMPORARY') \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.aclexplode(COALESCE( \
             database.datacl, pg_catalog.acldefault('d', database.datdba))) acl \
             WHERE acl.grantee = 0) \
         AND (SELECT count(*) = 2 AND bool_and(acl.privilege_type IN ('CONNECT', 'CREATE') \
                 AND NOT acl.is_grantable) \
             FROM pg_catalog.aclexplode(COALESCE( \
                 database.datacl, pg_catalog.acldefault('d', database.datdba))) acl \
             WHERE acl.grantee = (SELECT oid FROM pg_catalog.pg_roles \
                 WHERE rolname = current_user)) \
         FROM pg_catalog.pg_database database WHERE database.datname = current_database()",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    if !database_safe {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }
    Ok(identity)
}

pub(crate) async fn verify_runtime_role(
    connection: &mut PgConnection,
) -> Result<VerifiedIdentity, PersistenceError> {
    let identity = verify_login_attributes(connection, true).await?;
    let membership = sqlx::query_as::<_, (i64, bool, i64)>(
        "SELECT count(*), COALESCE(bool_and(parent.rolname = 'linex_runtime' \
             AND membership.inherit_option \
             AND NOT membership.set_option \
             AND NOT membership.admin_option), false), \
         (SELECT count(*) FROM pg_catalog.pg_auth_members incoming \
             WHERE incoming.roleid = (SELECT oid FROM pg_catalog.pg_roles \
                 WHERE rolname = current_user)) \
         FROM pg_catalog.pg_auth_members membership \
         JOIN pg_catalog.pg_roles parent ON parent.oid = membership.roleid \
         WHERE membership.member = (SELECT oid FROM pg_catalog.pg_roles WHERE rolname = current_user)",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    if membership != (1, true, 0) {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }

    let capability = sqlx::query_as::<_, (bool, bool, bool, bool, bool, bool, bool, i64)>(
        "SELECT role.rolcanlogin, role.rolsuper, role.rolcreatedb, role.rolcreaterole, \
         role.rolreplication, role.rolbypassrls, role.rolinherit, \
         (SELECT count(*) FROM pg_catalog.pg_auth_members nested WHERE nested.member = role.oid) \
         FROM pg_catalog.pg_roles role WHERE role.rolname = 'linex_runtime'",
    )
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?
    .ok_or_else(|| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    let (login, superuser, create_db, create_role, replication, bypass, inherit, memberships) =
        capability;
    if login
        || superuser
        || create_db
        || create_role
        || replication
        || bypass
        || !inherit
        || memberships != 0
    {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }

    let database_safe: bool = sqlx::query_scalar(
        "SELECT pg_catalog.pg_get_userbyid(database.datdba) <> current_user \
         AND pg_catalog.pg_get_userbyid(database.datdba) <> 'linex_runtime' \
         AND pg_catalog.has_database_privilege(current_user, current_database(), 'CONNECT') \
         AND NOT pg_catalog.has_database_privilege(current_user, current_database(), 'CREATE') \
         AND NOT pg_catalog.has_database_privilege(current_user, current_database(), 'TEMPORARY') \
         AND NOT EXISTS ( \
             SELECT 1 FROM pg_catalog.aclexplode(COALESCE( \
                 database.datacl, pg_catalog.acldefault('d', database.datdba))) \
             WHERE grantee = 0 \
         ) \
         FROM pg_catalog.pg_database database WHERE database.datname = current_database()",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRole))?;
    if !database_safe {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
    }
    Ok(identity)
}

pub(crate) async fn verify_owned_schema(
    connection: &mut PgConnection,
    expected: ExpectedIdentity<'_>,
) -> Result<VerifiedIdentity, PersistenceError> {
    let row = sqlx::query_as::<_, (String, bool, bool, bool)>(
        "SELECT pg_catalog.pg_get_userbyid(namespace.nspowner), \
         COALESCE(bool_and(class.relowner = namespace.nspowner), false), \
         COALESCE(bool_and(proc.proowner = namespace.nspowner), false), \
         count(DISTINCT class.relowner) = 1 \
         FROM pg_catalog.pg_namespace namespace \
         LEFT JOIN pg_catalog.pg_class class ON class.relnamespace = namespace.oid \
             AND class.relkind IN ('r', 'i', 'S', 'v', 'm', 'p') \
         LEFT JOIN pg_catalog.pg_proc proc ON proc.pronamespace = namespace.oid \
         WHERE namespace.nspname = 'linex' \
         GROUP BY namespace.nspowner",
    )
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureSchema))?
    .ok_or_else(|| PersistenceError::new(PersistenceErrorKind::InsecureSchema))?;
    let (owner, relations_owned, functions_owned, one_relation_owner) = row;
    let owner_expected = match expected {
        ExpectedIdentity::Exact(expected) => owner == expected,
        ExpectedIdentity::DifferentFromCurrent => {
            let current: String = sqlx::query_scalar("SELECT current_user::text")
                .fetch_one(&mut *connection)
                .await
                .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureSchema))?;
            owner != current
        }
    };
    if !owner_expected || !relations_owned || !functions_owned || !one_relation_owner {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureSchema));
    }
    Ok(VerifiedIdentity { role: owner })
}

async fn verify_migration_owner_role(
    connection: &mut PgConnection,
    owner: &str,
) -> Result<(), PersistenceError> {
    let safe: Option<bool> = sqlx::query_scalar(
        "SELECT role.rolcanlogin \
         AND NOT role.rolsuper \
         AND NOT role.rolcreatedb \
         AND NOT role.rolcreaterole \
         AND NOT role.rolreplication \
         AND NOT role.rolbypassrls \
         AND role.oid <> database.datdba \
         AND role.oid <> (SELECT oid FROM pg_catalog.pg_roles WHERE rolname = current_user) \
         AND role.rolname <> 'linex_runtime' \
         AND pg_catalog.has_database_privilege(role.oid, database.oid, 'CONNECT') \
         AND pg_catalog.has_database_privilege(role.oid, database.oid, 'CREATE') \
         AND NOT pg_catalog.has_database_privilege(role.oid, database.oid, 'TEMPORARY') \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_auth_members membership \
             WHERE membership.member = role.oid OR membership.roleid = role.oid) \
         FROM pg_catalog.pg_roles role \
         CROSS JOIN pg_catalog.pg_database database \
         WHERE role.rolname = $1 AND database.datname = current_database()",
    )
    .bind(owner)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureSchema))?;
    if safe != Some(true) {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureSchema));
    }
    Ok(())
}

pub(crate) async fn verify_runtime_installation(
    connection: &mut PgConnection,
) -> Result<(), PersistenceError> {
    verify_runtime_role(connection).await?;
    let owner = verify_owned_schema(connection, ExpectedIdentity::DifferentFromCurrent).await?;
    verify_migration_owner_role(connection, &owner.role).await?;
    verify_effective_privileges(connection).await?;
    verify_acl_contract(connection, &owner.role).await?;
    verify_structure(connection).await?;
    verify_rls(connection).await?;
    verify_routine_definitions(connection).await?;
    Ok(())
}

async fn verify_effective_privileges(
    connection: &mut PgConnection,
) -> Result<(), PersistenceError> {
    let privileges: bool = sqlx::query_scalar(
        "SELECT \
         pg_catalog.has_schema_privilege(current_user, 'linex', 'USAGE') \
         AND NOT pg_catalog.has_schema_privilege(current_user, 'linex', 'CREATE') \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_namespace namespace \
             WHERE namespace.nspname <> 'linex' \
                 AND namespace.nspname NOT LIKE 'pg_temp_%' \
                 AND namespace.nspname NOT LIKE 'pg_toast_temp_%' \
                 AND pg_catalog.has_schema_privilege( \
                     current_user, namespace.oid, 'CREATE')) \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'SELECT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'INSERT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'UPDATE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'DELETE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'TRUNCATE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'REFERENCES') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'TRIGGER') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.organizations', 'MAINTAIN') \
         AND pg_catalog.has_table_privilege(current_user, 'linex._sqlx_migrations', 'SELECT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex._sqlx_migrations', 'INSERT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex._sqlx_migrations', 'UPDATE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex._sqlx_migrations', 'DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.users', 'SELECT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.users', 'INSERT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.users', 'UPDATE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.users', 'DELETE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.users', 'lifecycle_state', 'UPDATE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.users', 'revision', 'UPDATE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.users', 'updated_at', 'UPDATE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.users', 'suspended_at', 'UPDATE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_identities', 'SELECT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_identities', 'INSERT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_identities', 'UPDATE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.github_identities', 'DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_verified_emails', 'SELECT') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_verified_emails', 'INSERT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.github_verified_emails', 'UPDATE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.github_verified_emails', 'DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.oauth_authorization_attempts', 'SELECT,INSERT,UPDATE,DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.oauth_completion_results', 'SELECT,INSERT,UPDATE,DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.sessions', 'SELECT,INSERT,UPDATE,DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.oauth_rate_limit_buckets', 'SELECT,INSERT,UPDATE,DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organization_memberships', 'SELECT,INSERT,UPDATE,DELETE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.projects', 'SELECT,INSERT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.projects', 'UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER,MAINTAIN') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.project_role_assignments', 'SELECT,INSERT,UPDATE,DELETE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.project_role_assignments', 'TRUNCATE,REFERENCES,TRIGGER,MAINTAIN') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.audit_events', 'INSERT') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.audit_events', 'SELECT,UPDATE,DELETE,TRUNCATE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.platform_idempotency_records', 'SELECT,INSERT,DELETE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.platform_idempotency_records', 'UPDATE,TRUNCATE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.platform_idempotency_records', 'id', 'UPDATE') \
         AND pg_catalog.has_table_privilege(current_user, 'linex.organization_idempotency_records', 'SELECT,INSERT,DELETE') \
         AND NOT pg_catalog.has_table_privilege(current_user, 'linex.organization_idempotency_records', 'UPDATE,TRUNCATE') \
         AND pg_catalog.has_column_privilege(current_user, 'linex.organization_idempotency_records', 'id', 'UPDATE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.try_uuid_v7(text)', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_organization_id()', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_is_valid()', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.can_access_organization(uuid)', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_user_id()', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.current_user_is_member(uuid)', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_bootstrap_operation()', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.current_user_is_owner(uuid)', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.current_user_has_project_access(uuid,uuid)', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_user_is_active()', 'EXECUTE') \
         AND pg_catalog.has_function_privilege(current_user, 'linex.context_can_access_user(uuid)', 'EXECUTE') \
         AND pg_catalog.to_regprocedure('linex.purge_expired_sessions(integer)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.lock_session_user(uuid)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.eligible_user_by_verified_email(text)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.purge_expired_platform_idempotency(integer)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.purge_expired_organization_idempotency(integer)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.delete_expired_platform_idempotency(uuid,bytea)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.delete_expired_organization_idempotency(uuid,uuid,bytea)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.delete_expired_project_role_idempotency(uuid,uuid,text,bytea)') IS NULL \
         AND pg_catalog.to_regprocedure('linex.enforce_assignable_project_membership()') IS NULL \
         AND pg_catalog.to_regprocedure('linex.enforce_owner_has_no_project_assignments()') IS NULL",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecurePrivileges))?;
    if !privileges {
        return Err(PersistenceError::new(
            PersistenceErrorKind::InsecurePrivileges,
        ));
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "one exact ACL query rejects unexpected grants across the complete schema"
)]
async fn verify_acl_contract(
    connection: &mut PgConnection,
    migration_owner: &str,
) -> Result<(), PersistenceError> {
    let acl_contract: bool = sqlx::query_scalar(
        "SELECT \
         (SELECT count(*) FILTER (WHERE acl.grantee = capability.oid) = 1 \
                 AND bool_and(acl.grantee = namespace.nspowner \
                     OR (acl.grantee = capability.oid \
                         AND acl.privilege_type = 'USAGE' AND NOT acl.is_grantable)) \
             FROM pg_catalog.pg_namespace namespace \
             CROSS JOIN pg_catalog.pg_roles capability \
             CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE( \
                 namespace.nspacl, pg_catalog.acldefault('n', namespace.nspowner))) acl \
             WHERE namespace.nspname = 'linex' AND capability.rolname = 'linex_runtime') \
         AND (SELECT count(*) FILTER (WHERE acl.grantee = capability.oid) = 217 \
                 AND bool_and(acl.grantee = class.relowner \
                     OR (acl.grantee = capability.oid AND NOT acl.is_grantable AND ( \
                         (class.relname IN ('execution_secret_pins', 'organization_secrets', 'project_secret_grants', 'secret_oci_check_targets', 'secret_value_envelopes', 'secret_value_versions', 'settings_secret_context', 'settings_secret_references') AND acl.privilege_type IN ('SELECT', 'INSERT')) \
                         OR (class.relname = 'organizations' AND acl.privilege_type IN \
                             ('SELECT', 'INSERT', 'UPDATE', 'DELETE')) \
                         OR (class.relname = 'users' AND acl.privilege_type IN \
                             ('SELECT', 'INSERT')) \
                         OR (class.relname = 'github_identities' AND acl.privilege_type IN \
                             ('SELECT', 'INSERT', 'UPDATE')) \
                         OR (class.relname = 'github_verified_emails' AND acl.privilege_type IN \
                             ('SELECT', 'INSERT', 'DELETE')) \
                         OR (class.relname IN ('oauth_authorization_attempts', \
                                 'oauth_completion_results', 'oauth_rate_limit_buckets') \
                             AND acl.privilege_type IN ('SELECT', 'INSERT', 'UPDATE', 'DELETE')) \
                         OR (class.relname = 'sessions' AND acl.privilege_type IN \
                             ('SELECT', 'INSERT', 'UPDATE', 'DELETE')) \
                         OR (class.relname = 'organization_memberships' \
                             AND acl.privilege_type IN ('SELECT', 'INSERT', 'UPDATE', 'DELETE')) \
                         OR (class.relname = 'projects' \
                             AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname = 'project_provider_mappings' AND acl.privilege_type IN ('SELECT','INSERT','UPDATE','DELETE')) \
                         OR (class.relname = 'project_task_git_bindings' AND acl.privilege_type IN ('SELECT','INSERT','DELETE')) \
                         OR (class.relname IN ('project_settings_revisions','project_settings_heads') AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname IN ('project_webhooks', 'project_webhook_routes', 'project_webhook_versions', 'project_setup_operations', 'project_setup_idempotency', 'project_setup_label_intents', 'project_setup_label_results', 'project_setup_observations', 'project_webhook_receipts', 'project_setup_provider_leases', 'project_setup_label_coordination') AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname='project_setup_idempotency' AND acl.privilege_type='DELETE') \
                         OR (class.relname IN ('tasks','task_deliveries','task_commands','task_events','executions','execution_snapshots','execution_snapshot_items','execution_assignments','execution_events','execution_runtime','execution_stage_results','execution_results','execution_corrections') AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname IN ('plane_ingested_deliveries','plane_ingestion_queue','task_git_observations','task_transition_intents','task_job_dispatch','task_jobs') AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname IN ('provider_effects','provider_effect_attempts','provider_effect_dispatch','provider_reconciliation','provider_reconciliation_dispatch','task_sync_health') AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname='provider_delivery_identities' AND acl.privilege_type='INSERT') \
                         OR (class.relname = 'project_lifecycle_records' AND acl.privilege_type IN ('SELECT','INSERT')) \
                         OR (class.relname = 'project_creation_idempotency' AND acl.privilege_type IN ('SELECT','INSERT','DELETE')) \
                         OR (class.relname = 'project_role_assignments' \
                             AND acl.privilege_type IN ('SELECT', 'INSERT', 'UPDATE', 'DELETE')) \
                         OR (class.relname = 'audit_events' \
                             AND acl.privilege_type = 'INSERT') \
                         OR (class.relname IN ('platform_idempotency_records', \
                                 'organization_idempotency_records') \
                             AND acl.privilege_type IN ('SELECT', 'INSERT', 'DELETE')) \
                         OR (class.relname IN ('codex_credential_heads', 'codex_credential_versions', 'codex_device_attempts', 'codex_execution_uses', 'codex_queue_reconciliation', 'codex_refresh_current', 'codex_use_state') AND acl.privilege_type IN ('SELECT', 'INSERT')) \
                         OR (class.relname = 'credential_key_write_gate' AND acl.privilege_type = 'SELECT') \
                         OR (class.relname = 'credential_key_rotations' AND acl.privilege_type IN ('SELECT', 'INSERT')) \
                         OR (class.relname = 'credential_key_references' AND acl.privilege_type IN ('INSERT', 'SELECT', 'DELETE')) \
                         OR (class.relname = 'plane_connection_idempotency' AND acl.privilege_type IN ('DELETE', 'INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_connection_limits' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_connection_observations' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_connection_operations' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_connections' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_credential_versions' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'plane_discovered_projects' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_installation_discoveries' AND acl.privilege_type IN ('SELECT', 'INSERT', 'DELETE')) \
                         OR (class.relname = 'github_installation_candidates' AND acl.privilege_type IN ('SELECT', 'INSERT')) \
                         OR (class.relname = 'github_app_user_budgets' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_connection_idempotency' AND acl.privilege_type IN ('DELETE', 'INSERT', 'SELECT')) \
                         OR (class.relname = 'github_connection_observations' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_connection_operations' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_connections' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_installation_budgets' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_installation_routes' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_lifecycle_deliveries' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_lifecycle_repository_removals' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_permission_observations' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_repositories' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = 'github_repository_selections' AND acl.privilege_type IN ('INSERT', 'SELECT')) \
                         OR (class.relname = '_sqlx_migrations' \
                             AND acl.privilege_type = 'SELECT')))) \
             FROM pg_catalog.pg_class class \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             CROSS JOIN pg_catalog.pg_roles capability \
             CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE( \
                 class.relacl, pg_catalog.acldefault('r', class.relowner))) acl \
             WHERE namespace.nspname = 'linex' \
                 AND class.relkind IN ('r', 'v', 'm', 'p', 'f') \
                 AND capability.rolname = 'linex_runtime') \
         AND (SELECT count(*) = 234 AND bool_and( \
                 ((class.relname = 'organization_secrets' AND attribute.attname IN ('revision','current_version_id','removed_at')) \
                  OR (class.relname IN ('secret_value_versions','project_secret_grants') AND attribute.attname='revoked_at') \
                  OR (class.relname IN ('secret_oci_check_targets','secret_value_envelopes') AND ((class.relname = 'secret_oci_check_targets' AND attribute.attname IN ('generation','hostname','repository')) OR (class.relname = 'secret_value_envelopes' AND attribute.attname IN ('key_version','nonce','ciphertext')))) \
                  OR (class.relname = 'users' \
                       AND attribute.attname IN (\
                           'lifecycle_state', 'revision', 'updated_at', 'suspended_at')) \
                  OR (class.relname IN ('platform_idempotency_records', \
                          'organization_idempotency_records') \
                       AND attribute.attname = 'id') \
                  OR (class.relname='github_installation_discoveries' AND attribute.attname IN ('state','health','fence','lease_until','state_hash','browser_binding_hash','algorithm','key_version','nonce','ciphertext')) \
                  OR (class.relname='codex_credential_heads' AND attribute.attname IN ('revision', 'active_version_id', 'kind', 'last_four', 'masked_identity', 'plan', 'health', 'checked_at', 'revoked_before', 'tested_used_percent', 'tested_resets_at', 'tested_rate_limited', 'tested_after_use')) \
                  OR (class.relname='codex_credential_versions' AND attribute.attname IN ('key_version', 'nonce', 'ciphertext')) \
                  OR (class.relname='codex_execution_uses' AND attribute.attname IN ('assignment_id', 'generation', 'serial', 'retry_used', 'reported', 'refresh_result')) \
                  OR (class.relname='codex_queue_reconciliation' AND attribute.attname IN ('due_at', 'scan_started_at', 'after_task')) \
                  OR (class.relname='codex_refresh_current' AND attribute.attname IN ('generation', 'material_id', 'key_version', 'nonce', 'ciphertext')) \
                  OR (class.relname='codex_use_state' AND attribute.attname IN ('issued', 'observed', 'observed_at', 'health', 'last_success_at', 'used_percent', 'resets_at', 'rate_limited', 'refresh_conflicts', 'failure')) \
                  OR (class.relname='codex_device_attempts' AND attribute.attname IN ('lease_until', 'state', 'error_code', 'finished_at', 'algorithm', 'key_version', 'nonce', 'ciphertext', 'active_version_id')) \
                  OR (class.relname='credential_key_write_gate' AND attribute.attname='key_version') \
                  OR (class.relname='credential_key_rotations' AND attribute.attname IN ('state','after_organization_id','envelopes_rotated','error_code','live_verified_at','retired_at','backup_evidence_id','backup_evidence_kind','backup_covered_through')) \
                  OR (class.relname IN ('plane_credential_versions','project_webhook_versions') AND attribute.attname IN ('key_version','nonce','ciphertext')) \
                  OR (class.relname = 'project_settings_heads' AND attribute.attname='number') \
                  OR (class.relname='project_webhooks' AND attribute.attname IN ('current_version_id','secret_number','updated_at')) \
                  OR (class.relname='project_setup_operations' AND attribute.attname IN ('state','fence','provider_generation','attempts','lease_until','retry_at','error_code','finished_at')) \
                  OR (class.relname='project_setup_label_intents' AND attribute.attname IN ('disposition')) \
                  OR (class.relname='project_setup_provider_leases' AND attribute.attname IN ('operation_id','generation','lease_until')) \
                  OR (class.relname='project_setup_label_coordination' AND attribute.attname IN ('effect_id','disposition','observed_id','observed_at')) \
                  OR (class.relname='plane_ingested_deliveries' AND attribute.attname IN ('accepted_at','processing_status')) \
                  OR (class.relname='plane_ingestion_queue' AND attribute.attname IN ('available_at','fence','finished_at','lease_until')) \
                  OR (class.relname='task_jobs' AND attribute.attname IN ('available_at','attempts','fence','lease_owner','lease_started_at','lease_until','last_error','disposition','finished_at','result_revision','publication_send_fence')) \
                  OR (class.relname='provider_effects' AND attribute.attname IN ('available_at','disposition','fence','attempts','lease_owner','lease_until','send_pending','reconciled','last_code','comment_id','action_id')) \
                  OR (class.relname='task_sync_health' AND attribute.attname IN ('disposition','last_code')) \
                  OR (class.relname='project_task_git_bindings' AND attribute.attname='invalidated') \
                  OR (class.relname='provider_reconciliation' AND attribute.attname IN ('available_at','fence','lease_owner','lease_until','cursor_id','cursor_until')) \
                  OR (class.relname IN ('provider_effect_dispatch','provider_reconciliation_dispatch') AND attribute.attname='due_at') \
                  OR (class.relname='task_job_dispatch' AND attribute.attname='due_at') \
                  OR (class.relname='tasks' AND attribute.attname IN ('lifecycle_state','scheduling_status','pause_reason','pause_until','revision','updated_at','work_item_title','work_item_priority','work_item_author','work_item_metadata_at','work_item_eligibility','work_item_eligibility_revision','work_item_eligibility_at','work_item_eligibility_setup_at','work_item_eligibility_setup_number')) \
                  OR (class.relname='execution_runtime' AND attribute.attname IN ('revision','phase','fence','assignment_id','deadline','started_at','ended_at','updated_at')) \
                  OR (class.relname = 'projects' AND attribute.attname IN ('display_name','lifecycle_state','revision','updated_at','deleted_at','recovery_deadline','grant_generation','latest_setup_number')) \
                  OR (class.relname = 'plane_connection_limits' AND attribute.attname IN ('blocked_until', 'generation', 'remaining', 'resets_at')) \
                  OR (class.relname = 'plane_connection_operations' AND attribute.attname IN ('attempts', 'complete', 'fence', 'finished_at', 'health', 'lease_until', 'retry_at', 'state')) \
                  OR (class.relname = 'plane_connections' AND attribute.attname IN ('check_sequence', 'removed_at', 'revision')) \
                  OR (class.relname = 'github_app_user_budgets' AND attribute.attname IN ('blocked_until', 'generation', 'remaining', 'resets_at')) \
                  OR (class.relname = 'github_connection_operations' AND attribute.attname IN ('algorithm', 'attempts', 'ciphertext', 'fence', 'finished_at', 'health', 'key_version', 'lease_until', 'nonce', 'retry_at', 'state')) \
                  OR (class.relname = 'github_connections' AND attribute.attname IN ('account_id', 'account_name', 'check_sequence', 'generation', 'removed_at', 'revision', 'state', 'verified_at')) \
                  OR (class.relname = 'github_installation_budgets' AND attribute.attname IN ('blocked_until', 'generation', 'remaining', 'resets_at')) \
                  OR (class.relname = 'github_repositories' AND attribute.attname IN ('archived', 'checked_at', 'default_branch', 'disabled', 'display_name', 'health', 'invalidated_at', 'latest_operation_id', 'verified_operation_id')) \
                 ) \
                 AND acl.grantee = capability.oid \
                 AND acl.privilege_type = 'UPDATE' AND NOT acl.is_grantable) \
             FROM pg_catalog.pg_attribute attribute \
             JOIN pg_catalog.pg_class class ON class.oid = attribute.attrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             CROSS JOIN pg_catalog.pg_roles capability \
             CROSS JOIN LATERAL pg_catalog.aclexplode(attribute.attacl) acl \
             WHERE namespace.nspname = 'linex' AND attribute.attnum > 0 \
                 AND NOT attribute.attisdropped AND attribute.attacl IS NOT NULL \
                 AND capability.rolname = 'linex_runtime') \
         AND (SELECT count(*) FILTER (WHERE acl.grantee = capability.oid) = 11 \
                 AND bool_and(acl.grantee = proc.proowner \
                     OR (acl.grantee = capability.oid \
                         AND acl.privilege_type = 'EXECUTE' AND NOT acl.is_grantable)) \
             FROM pg_catalog.pg_proc proc \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = proc.pronamespace \
             CROSS JOIN pg_catalog.pg_roles capability \
             CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE( \
                 proc.proacl, pg_catalog.acldefault('f', proc.proowner))) acl \
             WHERE namespace.nspname = 'linex' AND capability.rolname = 'linex_runtime') \
         AND (SELECT count(*) FILTER (WHERE acl.grantee = runtime.oid) = 1 \
                 AND count(*) FILTER (WHERE acl.grantee = owner.oid) = 2 \
                 AND count(*) FILTER (WHERE acl.grantee = capability.oid) = 0 \
                 AND bool_and(acl.grantee = database.datdba \
                     OR (acl.grantee = runtime.oid \
                         AND acl.privilege_type = 'CONNECT' AND NOT acl.is_grantable) \
                     OR (acl.grantee = owner.oid \
                         AND acl.privilege_type IN ('CONNECT', 'CREATE') \
                         AND NOT acl.is_grantable)) \
             FROM pg_catalog.pg_database database \
             CROSS JOIN pg_catalog.pg_roles runtime \
             CROSS JOIN pg_catalog.pg_roles capability \
             CROSS JOIN pg_catalog.pg_roles owner \
             CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE( \
                 database.datacl, pg_catalog.acldefault('d', database.datdba))) acl \
             WHERE database.datname = current_database() AND runtime.rolname = current_user \
                 AND capability.rolname = 'linex_runtime' AND owner.rolname = $1)",
    )
    .bind(migration_owner)
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecurePrivileges))?;
    if !acl_contract {
        return Err(PersistenceError::new(
            PersistenceErrorKind::InsecurePrivileges,
        ));
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "one aggregate catalog query verifies the inseparable schema-8 structural contract"
)]
async fn verify_structure(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let structure: bool = sqlx::query_scalar(
        "SELECT \
         (SELECT count(*) = 459 AND bool_and( \
                 (class.relkind = 'r' AND class.relname IN (\
                     'execution_secret_pins', 'organization_secrets', 'project_secret_grants', 'secret_oci_check_targets', 'secret_value_envelopes', 'secret_value_versions', 'settings_secret_context', 'settings_secret_references', '_sqlx_migrations', 'github_installation_candidates', 'github_installation_discoveries', 'codex_execution_uses', 'codex_queue_reconciliation', 'codex_refresh_current', 'codex_use_state', 'codex_credential_heads', 'codex_credential_versions', 'codex_device_attempts', 'credential_key_write_gate', 'credential_key_rotations', 'users', 'organizations', 'github_identities', \
                     'github_verified_emails', 'oauth_authorization_attempts', \
                     'oauth_completion_results', 'sessions', 'oauth_rate_limit_buckets', \
                     'organization_memberships', 'audit_events', \
                     'platform_idempotency_records', 'organization_idempotency_records', \
                     'projects', 'project_role_assignments', 'project_task_git_bindings', \
                     'task_sync_health','credential_key_references', 'plane_connection_idempotency',                      'plane_connection_limits',                      'plane_connection_observations',                      'plane_connection_operations',                      'plane_connections',                      'plane_credential_versions',                      'plane_discovered_projects', 'github_app_user_budgets', 'github_connection_idempotency', 'github_connection_observations', 'github_connection_operations', 'github_connections', 'github_installation_budgets', 'github_installation_routes', 'github_lifecycle_deliveries', 'github_lifecycle_repository_removals', 'github_permission_observations', 'github_repositories', 'github_repository_selections', 'project_provider_mappings', 'project_lifecycle_records', 'project_creation_idempotency', 'project_settings_revisions', 'project_settings_heads', 'project_webhooks', 'project_webhook_routes', 'project_webhook_versions', 'project_setup_operations', 'project_setup_idempotency', 'project_setup_label_intents', 'project_setup_label_results', 'project_setup_observations', 'project_webhook_receipts', 'project_setup_provider_leases', 'project_setup_label_coordination', 'tasks','task_deliveries','task_commands','task_events','executions','execution_snapshots','execution_snapshot_items','execution_assignments','execution_events','execution_runtime','execution_stage_results','execution_results','execution_corrections','provider_delivery_identities','plane_ingested_deliveries','plane_ingestion_queue','task_git_observations','task_transition_intents','task_job_dispatch','task_jobs','provider_effects','provider_effect_attempts','provider_effect_dispatch','provider_reconciliation','provider_reconciliation_dispatch')) \
                 OR (class.relkind = 'i' AND class.relname IN (\
                     'execution_secret_pins_pkey', 'execution_secret_pins_reference', 'executions_secret_settings_key', 'organization_secrets_current_version', 'organization_secrets_organization_id_id_kind_key', 'organization_secrets_pkey', 'project_secret_grants_author', 'project_secret_grants_organization_id_project_id_id_secret__key', 'project_secret_grants_pkey', 'project_secret_grants_project', 'project_secret_grants_secret', 'secret_oci_check_targets_pkey', 'secret_value_envelopes_key_version_nonce_key', 'secret_value_envelopes_pkey', 'secret_value_envelopes_rotation', 'secret_value_envelopes_version', 'secret_value_versions_author', 'secret_value_versions_kind', 'secret_value_versions_organization_id_secret_id_id_kind_key', 'secret_value_versions_organization_id_secret_id_number_key', 'secret_value_versions_pkey', 'settings_secret_context_pkey', 'settings_secret_context_number', 'settings_secret_references_grant', 'settings_secret_references_pkey', 'settings_secret_references_version', 'github_installation_candidates_pkey', 'github_installation_discoveries_actor_expiry', 'github_installation_discoveries_actor', 'github_installation_discoveries_rotation', 'github_discoveries_material', 'github_discoveries_org_id', 'github_discoveries_replay', 'github_installation_discoveries_pkey', 'codex_execution_uses_assignment', 'codex_execution_uses_pkey', 'codex_queue_reconciliation_due', 'codex_queue_reconciliation_pkey', 'codex_refresh_current_key_version_nonce_key', 'codex_refresh_current_material_id_key', 'codex_refresh_current_pkey', 'codex_refresh_current_rotation', 'codex_use_state_pkey', 'codex_versions_organization_id_unique', 'executions_codex_credential_pin', 'tasks_codex_queue', 'codex_credential_versions_pkey', 'codex_credential_versions_organization_id_id_kind_key', 'codex_credential_versions_key_version_nonce_key', 'codex_credential_versions_author', 'codex_credential_versions_rotation', 'codex_credential_heads_pkey', 'codex_device_attempts_pkey', 'codex_device_attempts_key_version_nonce_key', 'codex_device_attempts_actor', 'codex_device_attempts_latest', 'codex_device_attempts_version', 'codex_device_attempts_rotation', 'codex_device_attempts_active', 'codex_device_attempts_replay', 'credential_key_rotations_active', 'credential_key_rotations_actor', 'credential_key_rotations_pkey', 'credential_key_rotations_source', 'credential_key_write_gate_pkey', 'github_connection_operations_rotation', 'plane_credential_versions_rotation', 'project_webhook_versions_rotation', '_sqlx_migrations_pkey', 'users_pkey', 'organizations_pkey', \
                     'github_identities_pkey', 'github_identities_github_user_id_key', \
                     'github_verified_emails_pkey', 'github_verified_emails_one_primary', \
                     'github_verified_emails_normalized_email', \
                     'oauth_authorization_attempts_pkey', 'oauth_authorization_attempts_state_hash', \
                     'oauth_authorization_attempts_expiry', 'oauth_completion_results_pkey', \
                     'oauth_completion_results_expiry', 'sessions_pkey', \
                     'sessions_verifier_hash_key', 'sessions_user_id', 'sessions_cleanup', \
                     'sessions_active_user', 'sessions_replacement', \
                     'oauth_rate_limit_buckets_pkey', 'oauth_rate_limit_buckets_expiry', \
                     'organizations_created_by_user', 'organizations_page', \
                     'organization_memberships_pkey', 'organization_memberships_user_unique', \
                     'organization_memberships_id_organization_role_unique', \
                     'organization_memberships_user_page', \
                     'organization_memberships_organization_page', \
                     'organization_memberships_owners', 'audit_events_pkey', \
                     'audit_events_organization_time', 'audit_events_actor_time', \
                     'platform_idempotency_records_pkey', 'platform_idempotency_scope_unique', \
                     'platform_idempotency_expiry', 'organization_idempotency_records_pkey', \
                     'organization_idempotency_scope_unique', 'organization_idempotency_expiry', \
                     'projects_pkey', 'projects_id_organization_unique', \
                     'projects_organization_page', 'projects_created_by_user', \
                     'project_role_assignments_pkey', \
                     'project_role_assignments_membership_project_unique', \
                     'project_role_assignments_project_page', \
                     'project_role_assignments_membership_cleanup', \
                     'project_role_assignments_organization_project', \
                     'audit_events_project_time', \
                     'project_task_git_bindings_pkey', 'project_task_git_bindings_repository', \
                     'tasks_api_list','tasks_api_project_list','task_sync_health_pkey','task_sync_health_task_revision','credential_key_references_pkey','plane_connection_idempotency_actor',                      'plane_connection_idempotency_connection',                      'plane_connection_idempotency_expiry',                      'plane_connection_idempotency_operation',                      'plane_connection_idempotency_pkey',                      'plane_connection_limits_pkey',                      'plane_connection_observations_latest',                      'plane_connection_observations_pkey',                      'plane_connection_operations_actor',                      'plane_connection_operations_organization_id_connection_id_i_key',                      'plane_connection_operations_organization_id_connection_id_s_key',                      'plane_connection_operations_pkey',                      'plane_connection_operations_recovery',                      'plane_connection_operations_versions',                      'plane_connections_organization_id_id_current_version_id_key',                      'plane_connections_organization_id_id_key',                      'plane_connections_page',                      'plane_connections_pkey',                      'plane_connections_version',                      'plane_credential_versions_key',                      'plane_credential_versions_key_version_nonce_key',                      'plane_credential_versions_organization_id_connection_id_id_key',                      'plane_credential_versions_pkey',                      'plane_discovered_projects_pkey', 'plane_operations_observation_binding', 'github_app_user_budgets_pkey', 'github_connection_idempotency_actor', 'github_connection_idempotency_expiry', 'github_connection_idempotency_operation', 'github_connection_idempotency_pkey', 'github_connection_observations_pkey', 'github_connection_observations_repository', 'github_connection_operations_actor', 'github_connection_operations_key', 'github_connection_operations_key_version_nonce_key', 'github_connection_operations_organization_id_connection_id__key', 'github_connection_operations_organization_id_connection_id_key1', 'github_connection_operations_pkey', 'github_connection_operations_recovery', 'github_connection_operations_repository', 'github_connections_active_installation', 'github_connections_organization_id_id_app_id_installation_i_key', 'github_connections_organization_id_id_key', 'github_connections_page', 'github_connections_pkey', 'github_installation_budgets_pkey', 'github_installation_routes_lookup', 'github_installation_routes_pkey', 'github_lifecycle_deliveries_pkey', 'github_lifecycle_repository_removals_pkey', 'github_operation_repository_binding', 'github_permission_observations_pkey', 'github_repositories_latest_operation', 'github_repositories_pkey', 'github_repositories_verification', 'github_repository_selections_pkey', 'github_repository_selections_repository', 'plane_operations_workspace_binding', 'project_creation_idempotency_actor', 'project_creation_idempotency_expiry', 'project_creation_idempotency_project', 'project_creation_idempotency_pkey', 'project_lifecycle_records_scope', 'project_lifecycle_records_pkey', 'project_lifecycle_records_project_id_revision_key', 'project_provider_mappings_github', 'project_provider_mappings_plane', 'project_provider_mappings_enabled_plane', 'project_provider_mappings_pkey', 'projects_recovery_page', 'projects_active_page', 'projects_access_binding', 'projects_lifecycle_binding', 'project_settings_heads_pkey', 'project_settings_heads_scope', 'project_settings_revisions_author', 'project_settings_revisions_organization_id_project_id_id_key', 'project_settings_revisions_organization_id_project_id_numbe_key', 'project_settings_revisions_organization_id_project_id_proje_key', 'project_settings_revisions_pkey', 'project_settings_revisions_project', 'project_setup_idempotency_actor', 'project_setup_idempotency_operation', 'project_setup_idempotency_pkey', 'project_setup_label_coordination_effect', 'project_setup_label_coordination_pkey', 'project_setup_label_intents_connection', 'project_setup_label_intents_operation', 'project_setup_label_intents_organization_id_plane_connectio_key', 'project_setup_label_intents_organization_id_project_id_id_key', 'project_setup_label_intents_pkey', 'project_setup_label_results_pkey', 'project_setup_label_results_scope', 'project_setup_observations_pkey', 'project_setup_observations_recent', 'project_setup_operations_active', 'project_setup_operations_actor', 'project_setup_operations_github', 'project_setup_operations_github_observation', 'project_setup_operations_organization_id_plane_connection_i_key', 'project_setup_operations_organization_id_project_id_id_key', 'project_setup_operations_organization_id_project_id_number_key', 'project_setup_operations_pkey', 'project_setup_operations_plane', 'project_setup_operations_settings', 'project_setup_operations_webhook', 'project_setup_provider_leases_operation', 'project_setup_provider_leases_pkey', 'project_webhook_receipts_organization_id_plane_connection_i_key', 'project_webhook_receipts_pkey', 'project_webhook_receipts_recent', 'project_webhook_routes_organization_id_project_id_key', 'project_webhook_routes_pkey', 'project_webhook_versions_author', 'project_webhook_versions_key_version_nonce_key', 'project_webhook_versions_organization_id_project_id_id_key', 'project_webhook_versions_organization_id_project_id_number_key', 'project_webhook_versions_pkey', 'project_webhooks_organization_id_project_id_key', 'project_webhooks_pkey', 'project_webhooks_version', 'execution_assignments_organization_id_project_id_task_id_e_key1','execution_assignments_organization_id_project_id_task_id_e_key2','execution_assignments_organization_id_project_id_task_id_ex_key','execution_assignments_pkey','execution_corrections_actor_user_id','execution_corrections_assignment_id','execution_corrections_event_id','execution_corrections_number_key','execution_corrections_organization_id_project_id_task_id_ex_key','execution_corrections_pkey','execution_corrections_predecessor_id_key','execution_corrections_result_execution_id','execution_corrections_root','execution_corrections_snapshot_id','execution_corrections_stage_result_id','execution_events_actor','execution_events_assignment','execution_events_kind_binding','execution_events_organization_id_project_id_task_id_execut_key1','execution_events_organization_id_project_id_task_id_executi_key','execution_events_pkey','execution_events_task_event','execution_results_organization_id_project_id_task_id_execu_key1','execution_results_organization_id_project_id_task_id_execut_key','execution_results_outcome_key','execution_results_pkey','execution_runtime_assignment','execution_runtime_one_nonterminal','execution_runtime_phase_key','execution_runtime_pkey','execution_snapshot_items_organization_id_project_id_snapsho_key','execution_snapshot_items_pkey','execution_snapshot_items_task','execution_snapshots_organization_id_project_id_id_key','execution_snapshots_organization_id_project_id_task_id_id_s_key','execution_snapshots_pkey','execution_snapshots_settings','execution_snapshots_task_key','execution_stage_results_organization_id_project_id_task_id__key','execution_stage_results_organization_id_project_id_task_id_key1','execution_stage_results_pkey','executions_command','executions_organization_id_project_id_id_key','executions_organization_id_project_id_task_id_attempt_numbe_key','executions_organization_id_project_id_task_id_id_key','executions_pkey','executions_retention','executions_snapshot','executions_snapshot_binding','project_settings_identity_number','project_settings_retention_binding','task_commands_actor','task_commands_delivery','task_commands_organization_id_project_id_id_key','task_commands_organization_id_project_id_task_id_id_key','task_commands_organization_id_project_id_task_id_origin_sou_key','task_commands_pkey','task_commands_provider_source','task_commands_ui_source','task_deliveries_command_binding','task_deliveries_github','task_deliveries_project_identity_key','task_deliveries_organization_id_project_id_id_key','task_deliveries_pkey','task_deliveries_plane','task_deliveries_project','task_events_actor_user_id','task_events_command_id','task_events_delivery_id','task_events_organization_id_project_id_id_key','task_events_organization_id_project_id_task_id_revision_key','task_events_pkey','tasks_nonterminal_project','tasks_organization_id_project_id_id_key','tasks_page','tasks_pkey','tasks_plane_connection_id_plane_work_item_id_key','tasks_plane_source','tasks_settings','provider_delivery_identities_pkey','provider_delivery_identities_metadata_key','provider_delivery_identities_plane','plane_ingested_deliveries_pkey','plane_ingested_deliveries_raw_key_key','plane_ingested_deliveries_reference','plane_ingested_deliveries_secret','plane_ingestion_queue_due','plane_ingestion_queue_pkey','provider_delivery_identities_github','task_git_observations_connection','task_git_observations_pkey','task_transition_intents_execution','task_transition_intents_organization_id_project_id_task_id__key','task_transition_intents_pkey','task_transition_intents_settings','task_job_dispatch_due','task_job_dispatch_pkey','task_jobs_organization_id_id_kind_priority_key','task_jobs_pkey','task_jobs_result_event','task_transition_intents_job_execution','task_transition_intents_job_scope','provider_effect_attempts_pkey','provider_effect_dispatch_due','provider_effect_dispatch_pkey','provider_effects_git_observation','provider_effects_pkey','provider_effects_reconcile_page','provider_effects_reconcile_scope','provider_effects_route_kind','provider_effects_task','provider_reconciliation_cursor','provider_reconciliation_dispatch_due','provider_reconciliation_dispatch_pkey','provider_reconciliation_organization_id_project_id_plane_co_key','provider_reconciliation_pkey','provider_reconciliation_task','tasks_effect_plane_scope'))) \
             FROM pg_catalog.pg_class class \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex') \
         AND (SELECT count(*) = 1000 AND bool_and(attribute.atthasdef = ((class.relname='codex_credential_heads' AND attribute.attname='tested_after_use') OR (class.relname='codex_refresh_current' AND attribute.attname='kind') OR (class.relname='codex_use_state' AND attribute.attname IN ('issued','observed','refresh_conflicts')) OR (class.relname='codex_execution_uses' AND attribute.attname IN ('retry_used','reported')) OR (class.relname='credential_key_rotations' AND attribute.attname='envelopes_rotated') OR (class.relname='provider_effects' AND attribute.attname IN ('fence','attempts','send_pending','reconciled')) OR (class.relname='provider_reconciliation' AND attribute.attname='fence') OR (class.relname='task_jobs' AND attribute.attname IN ('attempts','fence')) OR ((class.relname='plane_ingested_deliveries' AND attribute.attname IN ('provider','processing_status')) OR (class.relname='plane_ingestion_queue' AND attribute.attname='fence')) OR (class.relname='provider_delivery_identities' AND attribute.attname='connection_id') OR (class.relname='task_deliveries' AND attribute.attname IN ('provider_api_identity','source_version_identity')) OR (class.relname='execution_corrections' AND attribute.attname='target_id') OR (class.relname='task_commands' AND attribute.attname='identity_delivery_id') OR (class.relname='tasks' AND attribute.attname='work_item_priority_band') OR (class.relname='projects' AND attribute.attname='ordinary_access') OR (class.relname='projects' AND attribute.attname='enabled_mapping_id') OR (class.relname='project_role_assignments' AND attribute.attname='project_available') OR (class.relname='execution_runtime' AND attribute.attname='terminal_execution_id') OR (class.relname='project_settings_revisions' AND attribute.attname='retention_days') OR (class.relname='task_deliveries' AND attribute.attname='connection_id') OR (class.relname='execution_stage_results' AND attribute.attname='event_kind') OR (class.relname='execution_results' AND attribute.attname='event_kind'))) \
             FROM pg_catalog.pg_attribute attribute \
             JOIN pg_catalog.pg_class class ON class.oid = attribute.attrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex' AND class.relkind = 'r' \
                 AND class.relname <> '_sqlx_migrations' \
                 AND attribute.attnum > 0 AND NOT attribute.attisdropped) \
         AND (SELECT count(*) = 2 AND bool_and(cst.convalidated \
                 AND pg_catalog.pg_get_constraintdef(cst.oid) = 'PRIMARY KEY (id)') \
             FROM pg_catalog.pg_constraint cst \
             WHERE cst.conrelid IN ('linex.users'::regclass, 'linex.organizations'::regclass) \
             AND cst.contype = 'p') \
         AND (SELECT count(*) = 8 AND bool_and(cst.convalidated \
                 AND pg_catalog.pg_get_constraintdef(cst.oid) = 'PRIMARY KEY (id)') \
             FROM pg_catalog.pg_constraint cst \
             WHERE cst.conrelid IN ('linex.users'::regclass, 'linex.organizations'::regclass, \
                 'linex.organization_memberships'::regclass, 'linex.audit_events'::regclass, \
                 'linex.platform_idempotency_records'::regclass, \
                 'linex.organization_idempotency_records'::regclass, \
                 'linex.projects'::regclass, 'linex.project_role_assignments'::regclass) \
             AND cst.contype = 'p') \
         AND (SELECT count(*) = 4 AND bool_and(cst.convalidated \
                 AND pg_catalog.pg_get_constraintdef(cst.oid) = \
                     'CHECK ((NOT (uuid_extract_version(id) IS DISTINCT FROM (7)::smallint)))' \
                 AND ((cst.conrelid = 'linex.users'::regclass \
                         AND cst.conname = 'users_id_uuid_v7') \
                     OR (cst.conrelid = 'linex.organizations'::regclass \
                         AND cst.conname = 'organizations_id_uuid_v7') \
                     OR (cst.conrelid = 'linex.projects'::regclass \
                         AND cst.conname = 'projects_id_uuid_v7') \
                     OR (cst.conrelid = 'linex.project_role_assignments'::regclass \
                         AND cst.conname = 'project_role_assignments_id_uuid_v7'))) \
             FROM pg_catalog.pg_constraint cst \
             WHERE cst.conrelid IN ('linex.users'::regclass, 'linex.organizations'::regclass, \
                 'linex.projects'::regclass, 'linex.project_role_assignments'::regclass) \
             AND cst.contype = 'c' \
             AND cst.conname IN ('users_id_uuid_v7', 'organizations_id_uuid_v7', \
                 'projects_id_uuid_v7', 'project_role_assignments_id_uuid_v7')) \
         AND (SELECT count(*) = 3 AND bool_and(\
                 pg_catalog.pg_get_constraintdef(cst.oid) = expected.definition) \
             FROM pg_catalog.pg_constraint cst \
             JOIN (VALUES \
                 ('organization_memberships_id_organization_role_unique', \
                    'UNIQUE (id, organization_id, role)'), \
                 ('project_role_assignments_membership_fk', \
                    'FOREIGN KEY (organization_membership_id, organization_id, membership_role) REFERENCES organization_memberships(id, organization_id, role)'), \
                 ('project_role_assignments_membership_role_member', \
                    'CHECK ((membership_role = ''member''::text))') \
             ) expected(name, definition) ON expected.name = cst.conname) \
         AND (SELECT count(*) = 362 AND bool_and(index.indisvalid AND index.indisready) \
             FROM pg_catalog.pg_index index \
             JOIN pg_catalog.pg_class class ON class.oid = index.indrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex') \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_constraint cst \
             JOIN pg_catalog.pg_class class ON class.oid = cst.conrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex' AND NOT cst.convalidated) \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_trigger trigger \
             JOIN pg_catalog.pg_class class ON class.oid = trigger.tgrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex' AND NOT trigger.tgisinternal) \
         AND (SELECT count(*) = 11 \
                 AND count(*) FILTER (WHERE proc.proname = 'context_user_is_active' \
                     AND proc.prosecdef AND proc.provolatile = 's') = 1 \
                 AND count(*) FILTER (WHERE proc.proname <> 'context_user_is_active' \
                     AND NOT proc.prosecdef) = 10 \
                 AND bool_and(NOT proc.proleakproof \
                     AND proc.proconfig = ARRAY['search_path=pg_catalog']::text[]) \
             FROM pg_catalog.pg_proc proc \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = proc.pronamespace \
             WHERE namespace.nspname = 'linex')",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureStructure))?;
    if !structure {
        return Err(PersistenceError::new(
            PersistenceErrorKind::InsecureStructure,
        ));
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "the exact RLS policy matrix is reviewed as one catalog contract"
)]
async fn verify_rls(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let rls: bool = sqlx::query_scalar(
        "SELECT \
         (SELECT count(*) = 96 AND bool_and(class.relrowsecurity AND class.relforcerowsecurity) \
             FROM pg_catalog.pg_class class \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex' AND class.relname IN ( \
                 'execution_secret_pins', 'organization_secrets', 'project_secret_grants', 'secret_oci_check_targets', 'secret_value_envelopes', 'secret_value_versions', 'settings_secret_context', 'settings_secret_references', \
                 'github_installation_candidates', 'github_installation_discoveries', 'codex_execution_uses', 'codex_queue_reconciliation', 'codex_refresh_current', 'codex_use_state', 'codex_credential_heads', 'codex_credential_versions', 'codex_device_attempts', 'credential_key_write_gate', 'credential_key_rotations', 'credential_key_references', 'task_sync_health', 'project_task_git_bindings', 'users', 'organizations', 'github_identities', 'github_verified_emails', \
                 'oauth_authorization_attempts', 'oauth_completion_results', 'sessions', \
                 'oauth_rate_limit_buckets', 'organization_memberships', 'audit_events', \
                 'platform_idempotency_records', 'organization_idempotency_records', \
                 'projects', 'project_role_assignments', \
                 'plane_connection_idempotency',                  'plane_connection_limits',                  'plane_connection_observations',                  'plane_connection_operations',                  'plane_connections',                  'plane_credential_versions',                  'plane_discovered_projects', 'github_app_user_budgets', 'github_connection_idempotency', 'github_connection_observations', 'github_connection_operations', 'github_connections', 'github_installation_budgets', 'github_installation_routes', 'github_lifecycle_deliveries', 'github_lifecycle_repository_removals', 'github_permission_observations', 'github_repositories', 'github_repository_selections', 'project_provider_mappings', 'project_lifecycle_records', 'project_creation_idempotency', 'project_settings_revisions', 'project_settings_heads', 'project_webhooks', 'project_webhook_routes', 'project_webhook_versions', 'project_setup_operations', 'project_setup_idempotency', 'project_setup_label_intents', 'project_setup_label_results', 'project_setup_observations', 'project_webhook_receipts', 'project_setup_provider_leases', 'project_setup_label_coordination', 'tasks','task_deliveries','task_commands','task_events','executions','execution_snapshots','execution_snapshot_items','execution_assignments','execution_events','execution_runtime','execution_stage_results','execution_results','execution_corrections','provider_delivery_identities','plane_ingested_deliveries','plane_ingestion_queue','task_git_observations','task_transition_intents','task_job_dispatch','task_jobs','provider_effects','provider_effect_attempts','provider_effect_dispatch','provider_reconciliation','provider_reconciliation_dispatch')) \
         AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_class class \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex' AND class.relkind = 'r' \
               AND class.relname <> '_sqlx_migrations' \
               AND (NOT class.relrowsecurity OR NOT class.relforcerowsecurity)) \
         AND (SELECT count(*) = 285 FROM pg_catalog.pg_policy policy \
             JOIN pg_catalog.pg_class class ON class.oid = policy.polrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             WHERE namespace.nspname = 'linex') \
         AND (SELECT count(*) = 285 AND bool_and( \
                 policy.polpermissive = (expected.policy_name NOT IN (\
                     'sessions_expired_delete_policy', \
                     'platform_idempotency_expired_delete_policy', \
                     'organization_idempotency_expired_delete_policy', \
                     'platform_idempotency_cleanup_lock_policy', \
                     'organization_idempotency_cleanup_lock_policy', 'projects_deletion_fence', 'project_roles_deletion_fence','project_setup_idempotency_expired','execution_snapshot_items_sealed','github_connection_operations_writer','github_connection_operations_writer_update','github_installation_discoveries_expired','github_installation_discoveries_writer','github_installation_discoveries_writer_update','plane_credential_versions_envelope_fence','plane_credential_versions_writer','project_webhook_versions_envelope_fence','project_webhook_versions_writer')) \
                 AND ((expected.runtime_only \
                       AND policy.polroles = ARRAY[(SELECT oid FROM pg_catalog.pg_roles \
                           WHERE rolname = 'linex_runtime')]) \
                      OR (NOT expected.runtime_only AND policy.polroles = ARRAY[0::oid])) \
                 AND policy.polcmd = expected.command) \
             FROM pg_catalog.pg_policy policy \
             JOIN pg_catalog.pg_class class ON class.oid = policy.polrelid \
             JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
             JOIN (VALUES \
                 ('execution_secret_pins', 'execution_secret_pins_manager', '*'::\"char\", true), \
                 ('organization_secrets', 'organization_secrets_grant_read', 'r'::\"char\", true), \
                 ('organization_secrets', 'organization_secrets_manage', '*'::\"char\", true), \
                 ('project_secret_grants', 'project_secret_grants_manage', '*'::\"char\", true), \
                 ('project_secret_grants', 'project_secret_grants_read', 'r'::\"char\", true), \
                 ('secret_oci_check_targets', 'secret_oci_check_targets_owner', '*'::\"char\", true), \
                 ('secret_oci_check_targets', 'secret_oci_check_targets_read', 'r'::\"char\", true), \
                 ('secret_value_envelopes', 'secret_value_envelopes_oci_check', 'r'::\"char\", true), \
                 ('secret_value_envelopes', 'secret_value_envelopes_insert', 'a'::\"char\", true), \
                 ('secret_value_envelopes', 'secret_value_envelopes_rotation_read', 'r'::\"char\", true), \
                 ('secret_value_envelopes', 'secret_value_envelopes_rotation_write', 'w'::\"char\", true), \
                 ('secret_value_versions', 'secret_value_versions_grant_read', 'r'::\"char\", true), \
                 ('secret_value_versions', 'secret_value_versions_manage', '*'::\"char\", true), \
                 ('settings_secret_context', 'settings_secret_context_configuration', '*'::\"char\", true), \
                 ('settings_secret_context', 'settings_secret_context_manager', 'r'::\"char\", true), \
                 ('settings_secret_references', 'settings_secret_references_configuration', '*'::\"char\", true), \
                 ('settings_secret_references', 'settings_secret_references_manager', 'r'::\"char\", true), \
                 ('audit_events', 'audit_secret_execution_use', 'a'::\"char\", true), \
                 ('execution_secret_pins', 'execution_secret_pins_authorized_insert', 'a'::\"char\", true), \
                 ('secret_value_envelopes', 'secret_value_envelopes_execution', 'r'::\"char\", true), \
                 ('audit_events', 'audit_codex_execution_use', 'a'::\"char\", true), \
                 ('codex_credential_heads', 'codex_heads_manager_read', 'r'::\"char\", true), \
                 ('codex_credential_versions', 'codex_versions_execution_read', 'r'::\"char\", true), \
                 ('codex_execution_uses', 'codex_execution_uses_manager', '*'::\"char\", true), \
                 ('codex_queue_reconciliation', 'codex_queue_dispatch', 'r'::\"char\", true), \
                 ('codex_queue_reconciliation', 'codex_queue_tenant', '*'::\"char\", true), \
                 ('codex_refresh_current', 'codex_refresh_execution_read', 'r'::\"char\", true), \
                 ('codex_refresh_current', 'codex_refresh_insert', 'a'::\"char\", true), \
                 ('codex_refresh_current', 'codex_refresh_owner_read', 'r'::\"char\", true), \
                 ('codex_refresh_current', 'codex_refresh_rotation', 'w'::\"char\", true), \
                 ('codex_refresh_current', 'codex_refresh_update', 'w'::\"char\", true), \
                 ('codex_use_state', 'codex_state_manager', '*'::\"char\", true), \
                 ('codex_use_state', 'codex_state_read', 'r'::\"char\", true), \
                 ('audit_events', 'audit_codex_attempt_cleanup', 'a'::\"char\", true), \
                 ('audit_events', 'audit_credential_rotation_denied', 'a'::\"char\", true), \
                 ('codex_credential_heads', 'codex_heads_operator', 'r'::\"char\", true), \
                 ('codex_credential_heads', 'codex_heads_owner', '*'::\"char\", true), \
                 ('codex_credential_versions', 'codex_versions_owner_write', 'a'::\"char\", true), \
                 ('codex_credential_versions', 'codex_versions_owners_read', 'r'::\"char\", true), \
                 ('codex_credential_versions', 'codex_versions_rotation', 'w'::\"char\", true), \
                 ('codex_device_attempts', 'codex_attempts_actor', '*'::\"char\", true), \
                 ('codex_device_attempts', 'codex_attempts_cleanup_read', 'r'::\"char\", true), \
                 ('codex_device_attempts', 'codex_attempts_cleanup_update', 'w'::\"char\", true), \
                 ('codex_device_attempts', 'codex_attempts_rotation_read', 'r'::\"char\", true), \
                 ('codex_device_attempts', 'codex_attempts_rotation_update', 'w'::\"char\", true), \
                 ('credential_key_references', 'credential_key_catalog_insert', 'a'::\"char\", true), \
                 ('credential_key_references', 'credential_key_catalog_read', 'r'::\"char\", true), \
                 ('credential_key_references', 'credential_key_catalog_retire', 'd'::\"char\", true), \
                 ('credential_key_rotations', 'credential_key_operations_dispatch_read', 'r'::\"char\", true), \
                 ('credential_key_rotations', 'credential_key_operations_dispatch_reject', 'w'::\"char\", true), \
                 ('credential_key_rotations', 'credential_key_operations_platform', '*'::\"char\", true), \
                 ('credential_key_write_gate', 'credential_key_gate_read', 'r'::\"char\", true), \
                 ('credential_key_write_gate', 'credential_key_gate_update', 'w'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_rotation_read', 'r'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_rotation_update', 'w'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_writer', 'a'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_writer_update', 'w'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_envelope_fence', 'w'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_rotation_read', 'r'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_rotation_update', 'w'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_writer', 'a'::\"char\", true), \
                 ('project_webhook_versions', 'project_webhook_versions_envelope_fence', 'w'::\"char\", true), \
                 ('project_webhook_versions', 'project_webhook_versions_rotation_read', 'r'::\"char\", true), \
                 ('project_webhook_versions', 'project_webhook_versions_rotation_update', 'w'::\"char\", true), \
                 ('project_webhook_versions', 'project_webhook_versions_writer', 'a'::\"char\", true), \
                 ('audit_events', 'audit_plane_work_task_create', 'a'::\"char\", true), \
                 ('github_connections', 'github_connections_plane_work_read', 'r'::\"char\", true), \
                 ('github_repositories', 'github_repositories_plane_work_read', 'r'::\"char\", true), \
                 ('plane_connection_limits', 'plane_connection_limits_plane_work', '*'::\"char\", true), \
                 ('plane_connections', 'plane_connections_callback_lock', 'w'::\"char\", true), \
                 ('plane_connections', 'plane_connections_callback_read', 'r'::\"char\", true), \
                 ('plane_connections', 'plane_connections_plane_work_lock', 'w'::\"char\", true), \
                 ('plane_connections', 'plane_connections_plane_work_read', 'r'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_plane_work', 'r'::\"char\", true), \
                 ('plane_ingested_deliveries', 'plane_ingested_deliveries_callback_accept', 'w'::\"char\", true), \
                 ('plane_ingested_deliveries', 'plane_ingested_deliveries_callback_append', 'a'::\"char\", true), \
                 ('plane_ingested_deliveries', 'plane_ingested_deliveries_callback_read', 'r'::\"char\", true), \
                 ('plane_ingested_deliveries', 'plane_ingested_deliveries_work_read', 'r'::\"char\", true), \
                 ('plane_ingested_deliveries', 'plane_ingested_deliveries_work_result', 'w'::\"char\", true), \
                 ('audit_events', 'audit_workflow_manager_transition', 'a'::\"char\", true), \
                 ('project_provider_mappings', 'project_provider_mappings_task_transition_read', 'r'::\"char\", true), \
                 ('projects', 'projects_task_transition_lock', 'w'::\"char\", true), \
                 ('plane_connections', 'plane_connections_effect_lock', 'w'::\"char\", true), \
                 ('plane_connections', 'plane_connections_effect_read', 'r'::\"char\", true), \
                 ('provider_effect_attempts', 'provider_effect_attempts_append', 'a'::\"char\", true), \
                 ('provider_effect_attempts', 'provider_effect_attempts_work_read', 'r'::\"char\", true), \
                 ('provider_effect_dispatch', 'provider_effect_dispatch_due_read', 'r'::\"char\", true), \
                 ('provider_effect_dispatch', 'provider_effect_dispatch_issue', 'a'::\"char\", true), \
                 ('provider_effect_dispatch', 'provider_effect_dispatch_update', 'w'::\"char\", true), \
                 ('provider_effect_dispatch', 'provider_effect_dispatch_work_read', 'r'::\"char\", true), \
                 ('provider_effects', 'provider_effects_issue', 'a'::\"char\", true), \
                 ('provider_effects', 'provider_effects_reconcile_page', 'r'::\"char\", true), \
                 ('provider_effects', 'provider_effects_update', 'w'::\"char\", true), \
                 ('provider_effects', 'provider_effects_work', 'r'::\"char\", true), \
                 ('provider_reconciliation', 'provider_reconciliation_issue', 'a'::\"char\", true), \
                 ('provider_reconciliation', 'provider_reconciliation_issue_read', 'r'::\"char\", true), \
                 ('provider_reconciliation', 'provider_reconciliation_read', 'r'::\"char\", true), \
                 ('provider_reconciliation', 'provider_reconciliation_update', 'w'::\"char\", true), \
                 ('provider_reconciliation_dispatch', 'provider_reconciliation_dispatch_due', 'r'::\"char\", true), \
                 ('provider_reconciliation_dispatch', 'provider_reconciliation_dispatch_issue', 'a'::\"char\", true), \
                 ('provider_reconciliation_dispatch', 'provider_reconciliation_dispatch_read', 'r'::\"char\", true), \
                 ('provider_reconciliation_dispatch', 'provider_reconciliation_dispatch_update', 'w'::\"char\", true), \
                 ('task_job_dispatch', 'task_job_dispatch_due_read', 'r'::\"char\", true), \
                 ('task_job_dispatch', 'task_job_dispatch_enqueue', 'a'::\"char\", true), \
                 ('task_job_dispatch', 'task_job_dispatch_update', 'w'::\"char\", true), \
                 ('task_job_dispatch', 'task_job_dispatch_work_read', 'r'::\"char\", true), \
                 ('task_jobs', 'task_jobs_enqueue', 'a'::\"char\", true), \
                 ('task_jobs', 'task_jobs_read', 'r'::\"char\", true), \
                 ('task_jobs', 'task_jobs_retained_read', 'r'::\"char\", true), \
                 ('task_jobs', 'task_jobs_retained_update', 'w'::\"char\", true), \
                 ('task_git_observations', 'task_git_observations_workflow', '*'::\"char\", true), \
                 ('task_transition_intents', 'task_transition_intents_workflow', '*'::\"char\", true), \
                 ('plane_ingestion_queue', 'plane_ingestion_queue_admit', 'a'::\"char\", true), \
                 ('plane_ingestion_queue', 'plane_ingestion_queue_dispatch', 'r'::\"char\", true), \
                 ('plane_ingestion_queue', 'plane_ingestion_queue_project_claim', 'r'::\"char\", true), \
                 ('plane_ingestion_queue', 'plane_ingestion_queue_work_read', 'r'::\"char\", true), \
                 ('plane_ingestion_queue', 'plane_ingestion_queue_work_update', 'w'::\"char\", true), \
                 ('project_provider_mappings', 'project_provider_mappings_plane_work_read', 'r'::\"char\", true), \
                 ('project_settings_revisions', 'project_settings_revisions_plane_work_read', 'r'::\"char\", true), \
                 ('project_setup_observations', 'project_setup_observations_plane_work_read', 'r'::\"char\", true), \
                 ('project_setup_operations', 'project_setup_operations_plane_work_read', 'r'::\"char\", true), \
                 ('project_webhook_receipts', 'project_webhook_receipts_plane_work_read', 'r'::\"char\", true), \
                 ('project_webhooks', 'project_webhooks_plane_work_read', 'r'::\"char\", true), \
                 ('projects', 'projects_plane_work_lock', 'w'::\"char\", true), \
                 ('provider_delivery_identities', 'provider_delivery_identities_plane_callback', 'a'::\"char\", true), \
                 ('task_deliveries', 'task_deliveries_plane_callback_append', 'a'::\"char\", true), \
                 ('task_deliveries', 'task_deliveries_plane_callback_read', 'r'::\"char\", true), \
                                  ('execution_assignments','execution_assignments_append','a'::\"char\",true), \
                 ('execution_assignments','execution_assignments_read','r'::\"char\",true), \
                 ('execution_corrections','execution_corrections_append','a'::\"char\",true), \
                 ('execution_corrections','execution_corrections_read','r'::\"char\",true), \
                 ('execution_events','execution_events_append','a'::\"char\",true), \
                 ('execution_events','execution_events_read','r'::\"char\",true), \
                 ('execution_results','execution_results_append','a'::\"char\",true), \
                 ('execution_results','execution_results_read','r'::\"char\",true), \
                 ('execution_runtime','execution_runtime_append','a'::\"char\",true), \
                 ('execution_runtime','execution_runtime_mutate','w'::\"char\",true), \
                 ('execution_runtime','execution_runtime_read','r'::\"char\",true), \
                 ('execution_snapshot_items','execution_snapshot_items_append','a'::\"char\",true), \
                 ('execution_snapshot_items','execution_snapshot_items_read','r'::\"char\",true), \
                 ('execution_snapshot_items','execution_snapshot_items_sealed','a'::\"char\",true), \
                 ('execution_snapshots','execution_snapshots_append','a'::\"char\",true), \
                 ('execution_snapshots','execution_snapshots_read','r'::\"char\",true), \
                 ('execution_stage_results','execution_stage_results_append','a'::\"char\",true), \
                 ('execution_stage_results','execution_stage_results_read','r'::\"char\",true), \
                 ('executions','executions_append','a'::\"char\",true), \
                 ('executions','executions_read','r'::\"char\",true), \
                 ('project_settings_heads','project_settings_heads_workflow_read','r'::\"char\",true), \
                 ('projects','projects_workflow_lock','w'::\"char\",true), \
                 ('task_commands','task_commands_append','a'::\"char\",true), \
                 ('task_commands','task_commands_read','r'::\"char\",true), \
                 ('task_deliveries','task_deliveries_append','a'::\"char\",true), \
                 ('task_deliveries','task_deliveries_read','r'::\"char\",true), \
                 ('task_events','task_events_append','a'::\"char\",true), \
                 ('task_events','task_events_read','r'::\"char\",true), \
                 ('task_sync_health','task_sync_health_issue','a'::\"char\",true), \
                 ('task_sync_health','task_sync_health_read','r'::\"char\",true), \
                 ('task_sync_health','task_sync_health_update','w'::\"char\",true), \
                 ('project_task_git_bindings','project_task_git_bindings_read','r'::\"char\",true), \
                 ('project_task_git_bindings','project_task_git_bindings_record','a'::\"char\",true), \
                 ('project_task_git_bindings','project_task_git_bindings_replace','d'::\"char\",true), \
                 ('project_task_git_bindings','project_task_git_bindings_invalidate','w'::\"char\",true), \
                 ('plane_connection_limits','plane_connection_limits_browser_refresh_read','r'::\"char\",true), \
                 ('plane_connection_limits','plane_connection_limits_browser_refresh_update','w'::\"char\",true), \
                 ('plane_connections','plane_connections_browser_refresh','r'::\"char\",true), \
                 ('plane_credential_versions','plane_credential_versions_browser_refresh','r'::\"char\",true), \
                 ('project_provider_mappings','project_provider_mappings_browser_refresh','r'::\"char\",true), \
                 ('project_settings_revisions','project_settings_revisions_browser_refresh','r'::\"char\",true), \
                 ('project_settings_revisions','project_settings_revisions_merge_task_read','r'::\"char\",true), \
                 ('project_setup_observations','project_setup_observations_browser_refresh','r'::\"char\",true), \
                 ('project_setup_operations','project_setup_operations_browser_refresh','r'::\"char\",true), \
                 ('project_webhook_receipts','project_webhook_receipts_browser_refresh','r'::\"char\",true), \
                 ('project_webhooks','project_webhooks_browser_refresh','r'::\"char\",true), \
                 ('sessions','sessions_browser_refresh','r'::\"char\",true), \
                 ('tasks','tasks_append','a'::\"char\",true), \
                 ('tasks','tasks_mutate','w'::\"char\",true), \
                 ('tasks','tasks_read','r'::\"char\",true), \
                 ('provider_delivery_identities','provider_delivery_identities_append','a'::\"char\",true), \
                 ('organizations','organizations_plane_setup_lock','w'::\"char\",true), \
                 ('organizations','organizations_plane_setup_read','r'::\"char\",true), \
                 ('plane_connection_limits','plane_connection_limits_project_setup','*'::\"char\",true), \
                 ('plane_credential_versions','plane_credential_versions_project_setup','r'::\"char\",true), \
                 ('project_provider_mappings','project_provider_mappings_plane_setup_read','r'::\"char\",true), \
                 ('project_setup_idempotency','project_setup_idempotency_configuration','*'::\"char\",true), \
                 ('project_setup_idempotency','project_setup_idempotency_expired','d'::\"char\",true), \
                 ('project_setup_label_coordination','project_setup_label_coordination_selected_resource','*'::\"char\",true), \
                 ('project_setup_label_intents','project_setup_label_intents_configuration','*'::\"char\",true), \
                 ('project_setup_label_results','project_setup_label_results_configuration','*'::\"char\",true), \
                 ('project_setup_observations','project_setup_observations_configuration','*'::\"char\",true), \
                 ('project_setup_operations','project_setup_operations_configuration','*'::\"char\",true), \
                 ('project_setup_provider_leases','project_setup_provider_leases_selected_resource','*'::\"char\",true), \
                 ('project_webhook_receipts','project_webhook_receipts_authenticated','a'::\"char\",true), \
                 ('project_webhook_receipts','project_webhook_receipts_callback_read','r'::\"char\",true), \
                 ('project_webhook_receipts','project_webhook_receipts_configuration','r'::\"char\",true), \
                 ('project_webhook_routes','project_webhook_routes_configuration','a'::\"char\",true), \
                 ('project_webhook_routes','project_webhook_routes_lookup','r'::\"char\",true), \
                 ('project_webhook_versions','project_webhook_versions_configuration','*'::\"char\",true), \
                 ('project_webhook_versions','project_webhook_versions_plane_setup_read','r'::\"char\",true), \
                 ('project_webhooks','project_webhooks_configuration','*'::\"char\",true), \
                 ('project_webhooks','project_webhooks_plane_setup_read','r'::\"char\",true), \
                 ('projects','projects_plane_setup_lock','w'::\"char\",true), \
                 ('projects','projects_plane_setup_read','r'::\"char\",true), \
                 ('github_connections', 'github_connections_project_configuration', 'r'::\"char\", true), \
                 ('github_repositories', 'github_repositories_project_configuration', 'r'::\"char\", true), \
                 ('plane_connection_operations', 'plane_connection_operations_project_configuration', 'r'::\"char\", true), \
                 ('plane_connections', 'plane_connections_project_configuration', 'r'::\"char\", true), \
                 ('plane_discovered_projects', 'plane_discovered_projects_project_configuration', 'r'::\"char\", true), \
                 ('project_creation_idempotency', 'project_creation_idempotency_owner', '*'::\"char\", true), \
                 ('project_lifecycle_records', 'project_lifecycle_records_configuration', '*'::\"char\", true), \
                 ('project_provider_mappings', 'project_provider_mappings_configuration', '*'::\"char\", true), \
                 ('project_settings_heads', 'project_settings_heads_configuration', '*'::\"char\", true), \
                 ('project_settings_revisions', 'project_settings_revisions_configuration', '*'::\"char\", true), \
                 ('project_role_assignments', 'project_roles_deletion_fence', '*'::\"char\", true), \
                 ('projects', 'projects_configure', 'w'::\"char\", true), \
                 ('projects', 'projects_create', 'a'::\"char\", true), \
                 ('projects', 'projects_deletion_fence', 'r'::\"char\", true), \
                 ('audit_events', 'audit_events_insert_policy', 'a'::\"char\", true), \
                 ('audit_events', 'audit_github_system_insert', 'a'::\"char\", true), \
                 ('github_app_user_budgets', 'github_app_user_budgets_discovery_actor', '*'::\"char\", true), \
                 ('github_installation_candidates', 'github_installation_candidates_discovery_actor', '*'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_actor', '*'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_expired', 'd'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_rotation_read', 'r'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_rotation_update', 'w'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_writer', 'a'::\"char\", true), \
                 ('github_installation_discoveries', 'github_installation_discoveries_writer_update', 'w'::\"char\", true), \
                 ('github_app_user_budgets', 'github_app_user_budgets_actor', '*'::\"char\", true), \
                 ('github_connection_idempotency', 'github_connection_idempotency_owner', '*'::\"char\", true), \
                 ('github_connection_observations', 'github_connection_observations_owner', '*'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_owner', '*'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_system_invalidate', 'w'::\"char\", true), \
                 ('github_connection_operations', 'github_connection_operations_system_read', 'r'::\"char\", true), \
                 ('github_connections', 'github_connections_owner', '*'::\"char\", true), \
                 ('github_connections', 'github_connections_system_invalidate', 'w'::\"char\", true), \
                 ('github_connections', 'github_connections_system_read', 'r'::\"char\", true), \
                 ('github_identities', 'github_identities_insert_policy', 'a'::\"char\", false), \
                 ('github_identities', 'github_identities_owner_maintenance_policy', 'r'::\"char\", false), \
                 ('github_identities', 'github_identities_select_policy', 'r'::\"char\", false), \
                 ('github_identities', 'github_identities_update_policy', 'w'::\"char\", false), \
                 ('github_installation_budgets', 'github_installation_budgets_project_setup', '*'::\"char\",true), \
                 ('github_installation_budgets', 'github_installation_budgets_connection', '*'::\"char\", true), \
                 ('github_installation_routes', 'github_installation_routes_lifecycle', 'r'::\"char\", true), \
                 ('github_installation_routes', 'github_installation_routes_owner_insert', 'a'::\"char\", true), \
                 ('github_installation_routes', 'github_installation_routes_verified', 'r'::\"char\", true), \
                 ('github_lifecycle_deliveries', 'github_lifecycle_deliveries_system', '*'::\"char\", true), \
                 ('github_lifecycle_repository_removals', 'github_lifecycle_repository_removals_system', '*'::\"char\", true), \
                 ('github_permission_observations', 'github_permission_observations_owner', '*'::\"char\", true), \
                 ('github_repositories', 'github_repositories_owner', '*'::\"char\", true), \
                 ('github_repositories', 'github_repositories_system_invalidate', 'w'::\"char\", true), \
                 ('github_repositories', 'github_repositories_system_read', 'r'::\"char\", true), \
                 ('github_repository_selections', 'github_repository_selections_owner', '*'::\"char\", true), \
                 ('github_verified_emails', 'github_verified_emails_delete_policy', 'd'::\"char\", false), \
                 ('github_verified_emails', 'github_verified_emails_insert_policy', 'a'::\"char\", false), \
                 ('github_verified_emails', 'github_verified_emails_owner_maintenance_policy', 'r'::\"char\", false), \
                 ('github_verified_emails', 'github_verified_emails_select_policy', 'r'::\"char\", false), \
                 ('oauth_authorization_attempts', 'oauth_authorization_attempts_context_policy', '*'::\"char\", false), \
                 ('oauth_completion_results', 'oauth_completion_results_context_policy', '*'::\"char\", false), \
                 ('oauth_rate_limit_buckets', 'oauth_rate_limit_buckets_context_policy', '*'::\"char\", false), \
                 ('organization_idempotency_records', 'organization_idempotency_cleanup_lock_policy', 'w'::\"char\", true), \
                 ('organization_idempotency_records', 'organization_idempotency_context_policy', '*'::\"char\", false), \
                 ('organization_idempotency_records', 'organization_idempotency_expired_delete_policy', 'd'::\"char\", true), \
                 ('organization_memberships', 'organization_memberships_context_policy', '*'::\"char\", false), \
                 ('organizations', 'organizations_context_policy', '*'::\"char\", false), \
                 ('organizations', 'organizations_github_lifecycle_lock', 'w'::\"char\", true), \
                 ('organizations', 'organizations_github_lifecycle_read', 'r'::\"char\", true), \
                 ('plane_connection_idempotency', 'plane_connection_idempotency_owner', '*'::\"char\", true), \
                 ('plane_connection_limits', 'plane_connection_limits_owner', '*'::\"char\", true), \
                 ('plane_connection_observations', 'plane_connection_observations_owner', '*'::\"char\", true), \
                 ('plane_connection_operations', 'plane_connection_operations_owner', '*'::\"char\", true), \
                 ('plane_connections', 'plane_connections_owner', '*'::\"char\", true), \
                 ('plane_credential_versions', 'plane_credential_versions_owner', '*'::\"char\", true), \
                 ('plane_discovered_projects', 'plane_discovered_projects_owner', '*'::\"char\", true), \
                 ('platform_idempotency_records', 'platform_idempotency_cleanup_lock_policy', 'w'::\"char\", true), \
                 ('platform_idempotency_records', 'platform_idempotency_context_policy', '*'::\"char\", false), \
                 ('platform_idempotency_records', 'platform_idempotency_expired_delete_policy', 'd'::\"char\", true), \
                 ('project_role_assignments', 'project_role_assignments_context_policy', '*'::\"char\", false), \
                 ('projects', 'projects_context_policy', 'r'::\"char\", false), \
                 ('sessions', 'sessions_context_policy', '*'::\"char\", false), \
                 ('sessions', 'sessions_expired_delete_policy', 'd'::\"char\", true), \
                 ('sessions', 'sessions_owner_maintenance_policy', '*'::\"char\", false), \
                 ('users', 'users_identity_insert_policy', 'a'::\"char\", true), \
                 ('users', 'users_owner_maintenance_policy', '*'::\"char\", false), \
                 ('users', 'users_platform_update_policy', 'w'::\"char\", true), \
                 ('users', 'users_select_policy', 'r'::\"char\", true), \
                 ('users', 'users_serialization_lock_policy', 'w'::\"char\", true) \
             ) expected(table_name, policy_name, command, runtime_only) \
               ON expected.table_name = class.relname AND expected.policy_name = policy.polname \
             WHERE namespace.nspname = 'linex')",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRls))?;
    if !rls {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRls));
    }
    verify_policy_expressions(connection).await?;
    crate::connection_catalog::verify(connection).await?;
    crate::github_catalog::verify(connection).await?;
    crate::project_catalog::verify(connection).await?;
    crate::settings_catalog::verify(connection).await?;
    crate::setup_catalog::verify(connection).await?;
    crate::workflow_catalog::verify(connection).await?;
    crate::codex_catalog::verify(connection).await?;
    crate::plane_ingestion_catalog::verify(connection).await?;
    crate::task_transition_catalog::verify(connection).await?;
    crate::outbox_catalog::verify(connection).await?;
    Ok(())
}

async fn verify_policy_expressions(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let policies = sqlx::query_as::<_, (String, String, Option<String>, Option<String>)>(
        "SELECT class.relname, policy.polname, \
         pg_catalog.pg_get_expr(policy.polqual, policy.polrelid), \
         pg_catalog.pg_get_expr(policy.polwithcheck, policy.polrelid) \
         FROM pg_catalog.pg_policy policy \
         JOIN pg_catalog.pg_class class ON class.oid = policy.polrelid \
         JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
         WHERE namespace.nspname = 'linex' \
         ORDER BY class.relname, policy.polname",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRls))?;

    if policies.len() != EXPECTED_POLICY_EXPRESSION_DIGESTS.len() {
        return Err(PersistenceError::new(PersistenceErrorKind::InsecureRls));
    }

    for (
        (table_name, policy_name, using_expression, with_check_expression),
        (expected_table_name, expected_policy_name, expected_digest),
    ) in policies
        .into_iter()
        .zip(EXPECTED_POLICY_EXPRESSION_DIGESTS.iter().copied())
    {
        let actual_digest = policy_expression_digest(
            using_expression.as_deref(),
            with_check_expression.as_deref(),
        )?;
        if table_name != expected_table_name
            || policy_name != expected_policy_name
            || actual_digest != expected_digest
        {
            return Err(PersistenceError::new(PersistenceErrorKind::InsecureRls));
        }
    }

    Ok(())
}

fn policy_expression_digest(
    using_expression: Option<&str>,
    with_check_expression: Option<&str>,
) -> Result<String, PersistenceError> {
    let mut digest = Sha384::new();
    for expression in [using_expression, with_check_expression] {
        match expression {
            None => digest.update([0]),
            Some(expression) => {
                let expression_length = u64::try_from(expression.len())
                    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRls))?;
                digest.update([1]);
                digest.update(expression_length.to_be_bytes());
                digest.update(expression.as_bytes());
            }
        }
    }

    let digest = digest.finalize();
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(&mut encoded, "{byte:02x}")
            .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureRls))?;
    }
    Ok(encoded)
}

async fn verify_routine_definitions(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let routines = sqlx::query_as::<_, (String, String)>(
        "SELECT proc.proname || '(' || pg_catalog.pg_get_function_identity_arguments(proc.oid) || ')', \
            pg_catalog.pg_get_functiondef(proc.oid) \
         FROM pg_catalog.pg_proc proc \
         JOIN pg_catalog.pg_namespace namespace ON namespace.oid = proc.pronamespace \
         WHERE namespace.nspname = 'linex' ORDER BY 1",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureStructure))?;
    if routines.len() != EXPECTED_ROUTINE_DEFINITION_DIGESTS.len() {
        return Err(PersistenceError::new(
            PersistenceErrorKind::InsecureStructure,
        ));
    }
    for ((signature, definition), (expected_signature, expected_digest)) in routines
        .into_iter()
        .zip(EXPECTED_ROUTINE_DEFINITION_DIGESTS.iter().copied())
    {
        let digest = Sha384::digest(definition.as_bytes());
        let mut encoded = String::with_capacity(digest.len() * 2);
        for byte in digest {
            write!(&mut encoded, "{byte:02x}")
                .map_err(|_| PersistenceError::new(PersistenceErrorKind::InsecureStructure))?;
        }
        if signature != expected_signature || encoded != expected_digest {
            return Err(PersistenceError::new(
                PersistenceErrorKind::InsecureStructure,
            ));
        }
    }
    Ok(())
}

pub(crate) async fn verify_history(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let rows = sqlx::query_as::<_, (i64, bool, Vec<u8>)>(
        "SELECT version, success, checksum FROM linex._sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::SchemaIncompatible))?;
    history_is_compatible(&embedded_migrator(), &rows)
}

fn history_is_compatible(
    migrator: &Migrator,
    rows: &[(i64, bool, Vec<u8>)],
) -> Result<(), PersistenceError> {
    if rows.iter().any(|(_, success, _)| !success) {
        return Err(PersistenceError::new(PersistenceErrorKind::MigrationFailed));
    }
    if rows
        .iter()
        .any(|(version, _, _)| *version > MAX_SCHEMA_VERSION)
    {
        return Err(PersistenceError::new(
            PersistenceErrorKind::SchemaIncompatible,
        ));
    }

    let expected = migrator.iter().collect::<Vec<_>>();
    for (index, (version, _, checksum)) in rows.iter().enumerate() {
        let Some(migration) = expected.get(index) else {
            return Err(PersistenceError::new(
                PersistenceErrorKind::SchemaIncompatible,
            ));
        };
        if *version != migration.version || checksum.as_slice() != migration.checksum.as_ref() {
            return Err(PersistenceError::new(
                PersistenceErrorKind::SchemaIncompatible,
            ));
        }
    }
    let current = rows.last().map(|row| row.0).unwrap_or_default();
    let expected_through_current = expected
        .iter()
        .take_while(|migration| migration.version <= current)
        .count();
    if !(MIN_SCHEMA_VERSION..=MAX_SCHEMA_VERSION).contains(&current)
        || rows.len() != expected_through_current
    {
        return Err(PersistenceError::new(
            PersistenceErrorKind::SchemaIncompatible,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod unit {
    use super::*;

    fn checksums() -> Vec<Vec<u8>> {
        embedded_migrator()
            .iter()
            .map(|migration| migration.checksum.to_vec())
            .collect()
    }

    #[test]
    fn compatibility_requires_the_exact_complete_history() {
        let migrator = embedded_migrator();
        let sums = checksums();
        let mut history = migrator
            .iter()
            .map(|migration| (migration.version, true, migration.checksum.to_vec()))
            .collect::<Vec<_>>();
        assert_eq!(history.last().map(|row| row.0), Some(MAX_SCHEMA_VERSION));
        assert!(history_is_compatible(&migrator, &history).is_ok());
        assert!(history_is_compatible(&migrator, &history[..history.len() - 1]).is_err());
        history.push((MAX_SCHEMA_VERSION + 1, true, vec![0; 48]));
        assert!(history_is_compatible(&migrator, &history).is_err());

        for history in [
            vec![],
            vec![(1, true, sums[0].clone())],
            vec![(2, true, sums[1].clone())],
            vec![(1, false, sums[0].clone())],
            vec![(1, true, vec![0; 48]), (2, true, sums[1].clone())],
            vec![(1, true, sums[0].clone()), (2, true, sums[1].clone())],
            vec![
                (1, true, sums[0].clone()),
                (2, true, sums[1].clone()),
                (3, true, sums[2].clone()),
            ],
            vec![
                (1, true, sums[0].clone()),
                (2, true, sums[1].clone()),
                (3, true, sums[2].clone()),
                (4, true, sums[3].clone()),
                (5, true, sums[4].clone()),
            ],
            vec![(1, true, sums[0].clone()), (6, true, vec![0; 48])],
        ] {
            assert!(history_is_compatible(&migrator, &history).is_err());
        }
    }
}
