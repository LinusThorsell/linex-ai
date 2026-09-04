const [target, owner, detail] = process.argv.slice(2);

if (!target || !owner || !detail) {
  console.error('deferred-target requires a target, owning work package, and explanation');
  process.exit(64);
}

console.error(`${target} is not available in M1.3; ${owner} owns ${detail}.`);
process.exit(2);
