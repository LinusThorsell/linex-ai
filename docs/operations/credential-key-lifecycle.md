# Deployment encryption key rotation and recovery

Migration `00000000000024_credential_key_lifecycle.sql` extends the Manager
runtime schema. Apply it with `manager migrate` using the normal separate
migration and runtime credentials. Migrations 1–23 remain frozen. Use a
schema-24 Manager build throughout the rollout. A schema-23 build cannot pass
schema-24 readiness. Preserve a verified pre-upgrade backup and the matching
deployment key material. After activation, recovery is forward with a
compatible build and the required keyring.

## Stage and cut over

1. Generate a distinct 32-byte cryptographically random key in the deployment
   secret facility. Choose a new version label, mount the file with the
   Manager's normal read-only permissions, and retain a separately controlled
   recoverable copy. Keep each label bound to the same bytes for its lifetime.
2. Roll schema-24 Manager with the old writer as
   `LINEX_ENCRYPTION_ACTIVE_KEY_VERSION` and the new key staged in
   `LINEX_ENCRYPTION_PREVIOUS_KEY_FILES`. Drain every earlier Manager version
   and confirm that all remaining and replacement replicas have both keys.
   Compare deployment secret revisions through the secret facility. Check the
   mounted key pair with `manager key-lifecycle check-mounted OLD NEW` on
   each replica and verify fresh readiness.
3. From a trusted Manager deployment environment, authenticate normally with
   GitHub OAuth as a configured Platform Administrator. Pass only the current
   Manager session cookie **value** through confidential, noninteractive
   standard input to each lifecycle command. Use a protected input mechanism
   that closes the stream after the value. Session material belongs outside
   shell arguments, environment variables, transcripts, files and logs.
4. Run `manager key-lifecycle start OLD NEW scheduled_rotation` and save the
   returned rotation ID. Supported reason codes are `scheduled_rotation`,
   `suspected_exposure` and `key_age`. The database drains admitted
   old-key writes before it makes the new version the only accepted writer.
   Replicas still configured with the old active key serve reads with both
   keys and reject credential writes. Roll Manager with the new active key
   and old key in the retained entries. Keep the failed-write interval short
   by coordinating the roll with cutover. Reattempt failed credential
   submissions after writer rollout.
5. Run `manager key-lifecycle status ROTATION_ID`. If the start output was
   lost, recover the latest rotation ID with `manager key-lifecycle status`.
   Any compatible Manager replica can resume work after a crash. The row lock ends
   when the batch transaction ends. A process restart requires only the
   existing configuration, keys and database. If a corrupt envelope blocks
   rotation, investigate the tenant-scoped audit record and recover the
   original authenticated credential under your existing recovery policy.
   After repairing the cause, use
   `manager key-lifecycle resume ROTATION_ID scheduled_rotation`.
   This records a successor operation with its own administrator, reason and
   correlation. Use the successor ID for status and retirement. Resume also
   lets a currently authorized administrator take over after revocation.
6. Expect `verified` and a database-observed `live_verified_at`. The old
   key stays required by readiness while retirement evidence is pending.

During staging and the writer roll, replicas verify both versions of signed
task pagination cursors. Once a replica removes the old key, it rejects
old-signed cursors. Restart task pagination from the first page when that
happens.

## Prove backup eligibility and retire

Inventory every retained PostgreSQL backup, export, snapshot and PITR timeline
that can restore a database point up to and including `live_verified_at`.
Include copies held by providers and operators and recovery points from
long-running backups. Use the recoverable database point and actual inventory
availability when assessing eligibility. Backup job completion time alone cannot
determine which ciphertext is recoverable. Record the inventory watermark and
evidence under a UUIDv7 receipt ID in the restricted operations evidence store.

- **Aged out.** After at least 30 days from `live_verified_at`, verify that
  every affected point and copy has physically expired or is no longer
  recoverable. Account for custody holds and longer actual retention.
- **Separate recovery.** Verify that separately controlled recovery material
  restores the old key for all affected backup sets and timelines. Record a
  successful isolated restoration or equivalent custody and integrity
  verification, the key version, the independently controlled recovery location
  and the approval record. Keep recovery material outside the database backup
  and service replica key mounts.

Run
`manager key-lifecycle retire ROTATION_ID EVIDENCE_KIND EVIDENCE_ID COVERED_THROUGH scheduled_rotation`
using `aged_out` or `separate_recovery`, the receipt ID, and the covered
through timestamp in RFC 3339 UTC. The command records the administrator's
attestation to the restricted evidence. Manager validates timing against
PostgreSQL and independently verifies live references across all credential
families under the writer guard. Remove the old version from deployment
keyring entries after `retired` is recorded. Confirm fresh startup and
readiness, current provider credential use and task pagination with the new
configuration. Preserve separate recovery material until the corresponding
backup sets age out.

## Restore a backup

1. Identify the restore point, matching schema/Manager version, and restricted
   evidence receipt. Retrieve the corresponding deployment keys separately
   from the backup. Restore into an isolated network with distinct database
   roles. Fence public ingress, provider effects and applied operator commands.
2. Inspect the restored metadata-only key catalog and write-gate version using
   the matching supported schema. Configure that writer as active and mount
   every additional required key from separate recovery. A restore can contain
   a pre-cutover gate, an interrupted rotation, or an unretired old key.
   Restore the entire corresponding database state, including operation and
   audit rows. Do not copy the production writer gate into an older restore.
3. Verify Manager startup and fresh readiness, tenant RLS and trusted
   credential authentication without printing recovered values. Reconcile
   recovered rotation state and reauthorize new lifecycle commands for the
   restored environment as needed. Retain a new evidence receipt for its
   backup timeline before taking any retirement decision.
4. Apply any forward migrations with the migration role and verify the result.
   Reconcile external obligations before enabling provider traffic. Remove
   ephemeral recovered material from the rehearsal environment once the
   verification record is saved.
