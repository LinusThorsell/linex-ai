import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('../../', import.meta.url)));
const policyPath = join(root, 'tooling/policies/postgres-boundary-policy.json');
const observationsPath = join(root, 'tooling/policies/postgres-boundary-observations.json');
const ADR_0016_POLICY_SHA256 = '89005b2f899819d0865cfb67d68dffb0f1d5a2d8d6767ae0a3fd9a659bfcc89c';
// This is deliberately independent of the delete-only M2R.1 policy. That policy
// records the maximum debt that M2R was allowed to remove; it must not remain an
// authority for the accepted final state after the generated observations change.
const M2R_FINAL_ROUTINE_DEFINITION_COUNTS = new Map([
  ['linex.can_access_organization(uuid)/function', 2],
  ['linex.context_bootstrap_operation()/function', 1],
  ['linex.context_can_access_user(uuid)/function', 1],
  ['linex.context_is_valid()/function', 3],
  ['linex.context_organization_id()/function', 1],
  ['linex.context_user_id()/function', 1],
  ['linex.context_user_is_active()/function', 1],
  ['linex.current_user_has_project_access(uuid,uuid)/function', 1],
  ['linex.current_user_is_member(uuid)/function', 2],
  ['linex.current_user_is_owner(uuid)/function', 1],
  ['linex.try_uuid_v7(text)/function', 1],
]);
const SQL_IDENTIFIER = String.raw`(?:(?:"(?:""|[^"])+")|(?:[A-Za-z_][A-Za-z0-9_$]*))`;
const SQL_QUALIFIED_NAME = String.raw`${SQL_IDENTIFIER}(?:\s*\.\s*${SQL_IDENTIFIER})?`;

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function lineAt(source, offset) {
  return source.slice(0, offset).split('\n').length;
}

function sha256(value) {
  return createHash('sha256').update(value.replaceAll('\r\n', '\n').trim()).digest('hex');
}

function stable(value) {
  if (Array.isArray(value)) return value.map(stable);
  if (value !== null && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value)
        .sort(([left], [right]) => left.localeCompare(right))
        .map(([key, nested]) => [key, stable(nested)]),
    );
  }
  return value;
}

function normalizedRecords(records) {
  return records.map((record) => JSON.stringify(stable(record))).sort();
}

function compareRecords(actual, expected, description) {
  const actualRecords = normalizedRecords(actual);
  const expectedRecords = normalizedRecords(expected);
  if (JSON.stringify(actualRecords) === JSON.stringify(expectedRecords)) return;
  const remainingActual = [...actualRecords];
  const missing = [];
  for (const record of expectedRecords) {
    const index = remainingActual.indexOf(record);
    if (index >= 0) remainingActual.splice(index, 1);
    else missing.push(record);
  }
  throw new Error(
    `${description} drifted.` +
      (missing.length ? `\nMissing or changed:\n${missing.join('\n')}` : '') +
      (remainingActual.length ? `\nUnexpected or changed:\n${remainingActual.join('\n')}` : ''),
  );
}

function assertMultisetSubset(actual, maximum, description) {
  const remaining = [...maximum];
  for (const record of actual) {
    const index = remaining.indexOf(record);
    assert(index >= 0, `${description} is not in ADR-0016's delete-only maximum: ${record}`);
    remaining.splice(index, 1);
  }
}

function sqlStringStart(source, offset) {
  if (source[offset] === "'") return { escape: false, prefix: 0 };
  if (
    /[eE]/.test(source[offset] ?? '') &&
    source[offset + 1] === "'" &&
    !/[A-Za-z0-9_$]/.test(source[offset - 1] ?? '')
  ) {
    return { escape: true, prefix: 1 };
  }
  return null;
}

function readSqlString(source, offset) {
  const start = sqlStringStart(source, offset);
  if (!start) return null;
  let cursor = offset + start.prefix + 1;
  let value = '';
  while (cursor < source.length) {
    const character = source[cursor];
    if (character === "'" && source[cursor + 1] === "'") {
      value += "'";
      cursor += 2;
      continue;
    }
    if (character === "'") return { end: cursor + 1, value };
    if (start.escape && character === '\\') {
      const escaped = source[cursor + 1];
      assert(
        escaped !== undefined,
        `unterminated PostgreSQL escape string at line ${lineAt(source, offset)}`,
      );
      const replacements = { b: '\b', f: '\f', n: '\n', r: '\r', t: '\t', v: '\v' };
      if (Object.hasOwn(replacements, escaped)) {
        value += replacements[escaped];
        cursor += 2;
        continue;
      }
      const hex = source.slice(cursor + 1).match(/^x([0-9a-f]{1,2})/i);
      if (hex) {
        value += String.fromCodePoint(Number.parseInt(hex[1], 16));
        cursor += hex[0].length + 1;
        continue;
      }
      const octal = source.slice(cursor + 1).match(/^([0-7]{1,3})/);
      if (octal) {
        value += String.fromCodePoint(Number.parseInt(octal[1], 8));
        cursor += octal[0].length + 1;
        continue;
      }
      const unicode = source.slice(cursor + 1).match(/^u([0-9a-f]{4})/i);
      if (unicode) {
        value += String.fromCodePoint(Number.parseInt(unicode[1], 16));
        cursor += unicode[0].length + 1;
        continue;
      }
      const longUnicode = source.slice(cursor + 1).match(/^U([0-9a-f]{8})/);
      if (longUnicode) {
        value += String.fromCodePoint(Number.parseInt(longUnicode[1], 16));
        cursor += longUnicode[0].length + 1;
        continue;
      }
      value += escaped;
      cursor += 2;
      continue;
    }
    value += character;
    cursor += 1;
  }
  throw new Error(`unterminated PostgreSQL string at line ${lineAt(source, offset)}`);
}

function readSqlStringSequence(source, offset) {
  const first = readSqlString(source, offset);
  if (!first) return null;
  let end = first.end;
  let value = first.value;
  while (end < source.length) {
    let cursor = end;
    let sawNewline = false;
    while (cursor < source.length) {
      if (/\s/.test(source[cursor])) {
        sawNewline ||= source[cursor] === '\n';
        cursor += 1;
        continue;
      }
      if (source.startsWith('--', cursor)) {
        const commentEnd = source.indexOf('\n', cursor + 2);
        if (commentEnd < 0) return { end, value };
        sawNewline = true;
        cursor = commentEnd + 1;
        continue;
      }
      if (source.startsWith('/*', cursor)) {
        const commentStart = cursor;
        let depth = 1;
        cursor += 2;
        while (cursor < source.length && depth > 0) {
          if (source.startsWith('/*', cursor)) {
            depth += 1;
            cursor += 2;
          } else if (source.startsWith('*/', cursor)) {
            depth -= 1;
            cursor += 2;
          } else {
            sawNewline ||= source[cursor] === '\n';
            cursor += 1;
          }
        }
        assert(
          depth === 0,
          `unterminated PostgreSQL block comment at line ${lineAt(source, commentStart)}`,
        );
        continue;
      }
      break;
    }
    const next = readSqlString(source, cursor);
    if (!next) break;
    assert(
      sawNewline,
      `adjacent PostgreSQL body strings lack a separating newline at line ${lineAt(source, cursor)}`,
    );
    value += next.value;
    end = next.end;
  }
  return { end, value };
}

function readDollarString(source, offset) {
  const match = source.slice(offset).match(/^\$[A-Za-z_][A-Za-z0-9_]*\$|^\$\$/);
  if (!match) return null;
  const contentStart = offset + match[0].length;
  const contentEnd = source.indexOf(match[0], contentStart);
  assert(
    contentEnd >= 0,
    `unterminated PostgreSQL dollar string at line ${lineAt(source, offset)}`,
  );
  return { end: contentEnd + match[0].length, value: source.slice(contentStart, contentEnd) };
}

function maskSql(source, { maskDollarBodies = true } = {}) {
  let result = '';
  let offset = 0;
  let blockDepth = 0;
  let state = 'normal';
  const masked = (value) => value.replace(/[^\n]/g, ' ');
  while (offset < source.length) {
    if (state === 'line-comment') {
      const character = source[offset];
      result += character === '\n' ? '\n' : ' ';
      offset += 1;
      if (character === '\n') state = 'normal';
      continue;
    }
    if (state === 'block-comment') {
      if (source.startsWith('/*', offset)) {
        result += '  ';
        blockDepth += 1;
        offset += 2;
      } else if (source.startsWith('*/', offset)) {
        result += '  ';
        blockDepth -= 1;
        offset += 2;
        if (blockDepth === 0) state = 'normal';
      } else {
        result += source[offset] === '\n' ? '\n' : ' ';
        offset += 1;
      }
      continue;
    }
    if (source.startsWith('--', offset)) {
      result += '  ';
      state = 'line-comment';
      offset += 2;
      continue;
    }
    if (source.startsWith('/*', offset)) {
      result += '  ';
      state = 'block-comment';
      blockDepth = 1;
      offset += 2;
      continue;
    }
    const single = readSqlString(source, offset);
    if (single) {
      result += masked(source.slice(offset, single.end));
      offset = single.end;
      continue;
    }
    if (source[offset] === '"') {
      const start = offset;
      offset += 1;
      while (offset < source.length) {
        if (source[offset] === '"' && source[offset + 1] === '"') offset += 2;
        else if (source[offset] === '"') {
          offset += 1;
          break;
        } else offset += 1;
      }
      assert(
        source[offset - 1] === '"',
        `unterminated PostgreSQL identifier at line ${lineAt(source, start)}`,
      );
      result += source.slice(start, offset);
      continue;
    }
    const dollar = readDollarString(source, offset);
    if (dollar) {
      result += maskDollarBodies
        ? masked(source.slice(offset, dollar.end))
        : source.slice(offset, dollar.end);
      offset = dollar.end;
      continue;
    }
    result += source[offset];
    offset += 1;
  }
  assert(state !== 'block-comment', 'unterminated PostgreSQL block comment');
  return result;
}

export function splitSqlStatements(source, sourcePath = '<SQL>') {
  const masked = maskSql(source);
  const statements = [];
  let start = 0;
  for (let offset = 0; offset < masked.length; offset += 1) {
    if (masked[offset] !== ';') continue;
    const text = source.slice(start, offset + 1).trim();
    if (maskSql(text).trim()) {
      const textOffset = source.indexOf(text, start);
      statements.push({ line: lineAt(source, textOffset), path: sourcePath, text });
    }
    start = offset + 1;
  }
  const remainder = source.slice(start).trim();
  assert(!maskSql(remainder).trim(), `${sourcePath} contains an unterminated SQL statement`);
  return statements;
}

function unquoteIdentifier(value) {
  const trimmed = value.trim();
  return trimmed.startsWith('"')
    ? trimmed.slice(1, -1).replaceAll('""', '"')
    : trimmed.toLowerCase();
}

function identifierParts(value) {
  const parts = [...value.matchAll(new RegExp(SQL_IDENTIFIER, 'g'))].map((match) =>
    unquoteIdentifier(match[0]),
  );
  assert(parts.length > 0 && parts.length <= 2, `invalid PostgreSQL qualified name ${value}`);
  return parts;
}

function parseQualifiedName(value) {
  const parts = identifierParts(value);
  return parts.length === 1
    ? { schema: 'public', name: parts[0] }
    : { schema: parts[0], name: parts[1] };
}

function matchingParen(masked, opening) {
  let depth = 0;
  for (let offset = opening; offset < masked.length; offset += 1) {
    if (masked[offset] === '(') depth += 1;
    if (masked[offset] === ')') {
      depth -= 1;
      if (depth === 0) return offset;
    }
  }
  return -1;
}

function splitDelimited(value) {
  const masked = maskSql(value, { maskDollarBodies: false });
  const parts = [];
  let start = 0;
  let parens = 0;
  let brackets = 0;
  for (let offset = 0; offset < masked.length; offset += 1) {
    if (masked[offset] === '(') parens += 1;
    else if (masked[offset] === ')') parens -= 1;
    else if (masked[offset] === '[') brackets += 1;
    else if (masked[offset] === ']') brackets -= 1;
    else if (masked[offset] === ',' && parens === 0 && brackets === 0) {
      parts.push(value.slice(start, offset).trim());
      start = offset + 1;
    }
  }
  parts.push(value.slice(start).trim());
  return parts.filter(Boolean);
}

function canonicalType(value) {
  const aliases = new Map([
    ['bool', 'boolean'],
    ['int', 'integer'],
    ['int4', 'integer'],
    ['varchar', 'character varying'],
  ]);
  const normalized = value
    .replace(/\s+/g, ' ')
    .replace(/\s*\.\s*/g, '.')
    .replace(/\s*\[\s*\]/g, '[]')
    .trim()
    .toLowerCase();
  return aliases.get(normalized) ?? normalized;
}

function identityArgumentTypes(value) {
  const knownTypeStarts = new Set([
    'bigint',
    'boolean',
    'bytea',
    'character',
    'date',
    'double',
    'inet',
    'int',
    'int4',
    'integer',
    'json',
    'jsonb',
    'numeric',
    'real',
    'smallint',
    'text',
    'timestamp',
    'uuid',
    'varchar',
  ]);
  return splitDelimited(value).flatMap((argument) => {
    const withoutDefault = argument.split(/\bDEFAULT\b|=(?!=)/i, 1)[0].trim();
    const tokens = withoutDefault.split(/\s+/);
    let mode = 'IN';
    if (/^(IN|OUT|INOUT|VARIADIC)$/i.test(tokens[0])) mode = tokens.shift().toUpperCase();
    if (mode === 'OUT') return [];
    if (
      tokens.length > 1 &&
      !knownTypeStarts.has(tokens[0].toLowerCase()) &&
      !tokens[0].includes('.')
    ) {
      tokens.shift();
    }
    return [canonicalType(tokens.join(' '))];
  });
}

function sqlTokens(source) {
  const masked = maskSql(source);
  const tokens = [];
  let offset = 0;
  while (offset < masked.length) {
    if (/\s/.test(masked[offset])) {
      offset += 1;
      continue;
    }
    if (masked[offset] === '"') {
      const start = offset;
      offset += 1;
      while (offset < masked.length) {
        if (masked[offset] === '"' && masked[offset + 1] === '"') offset += 2;
        else if (masked[offset] === '"') {
          offset += 1;
          break;
        } else offset += 1;
      }
      const raw = source.slice(start, offset);
      tokens.push({ end: offset, kind: 'identifier', start, value: unquoteIdentifier(raw) });
      continue;
    }
    const identifier = masked.slice(offset).match(/^[A-Za-z_][A-Za-z0-9_$]*/);
    if (identifier) {
      tokens.push({
        end: offset + identifier[0].length,
        kind: 'identifier',
        start: offset,
        value: identifier[0].toLowerCase(),
      });
      offset += identifier[0].length;
      continue;
    }
    tokens.push({ end: offset + 1, kind: 'symbol', start: offset, value: masked[offset] });
    offset += 1;
  }
  return tokens;
}

const SQL_CALL_KEYWORDS = new Set([
  'and',
  'array',
  'case',
  'coalesce',
  'exists',
  'if',
  'in',
  'nullif',
  'not',
  'or',
  'over',
  'row',
  'values',
  'when',
]);

function isRelationConstructor(tokens, index) {
  const previous = tokens.slice(Math.max(0, index - 3), index).map((token) => token.value);
  const joined = previous.join(' ');
  return (
    /(?:^| )insert into$/.test(joined) ||
    /(?:^| )create table$/.test(joined) ||
    /(?:^| )alter table$/.test(joined) ||
    previous.at(-1) === 'references'
  );
}

function routineCalls(source, { includeUnqualified = false, knownNames = null } = {}) {
  const tokens = sqlTokens(source);
  const calls = [];
  for (let index = 0; index < tokens.length; index += 1) {
    const first = tokens[index];
    if (first.kind !== 'identifier') continue;
    if (
      tokens[index + 1]?.value === '.' &&
      tokens[index + 2]?.kind === 'identifier' &&
      tokens[index + 3]?.value === '('
    ) {
      if (!isRelationConstructor(tokens, index)) {
        calls.push({ schema: first.value, name: tokens[index + 2].value });
      }
      index += 2;
      continue;
    }
    if (tokens[index + 1]?.value !== '(' || tokens[index - 1]?.value === '.') continue;
    if (SQL_CALL_KEYWORDS.has(first.value)) continue;
    if (knownNames?.has(first.value)) calls.push({ schema: 'linex', name: first.value });
    else if (includeUnqualified) calls.push({ schema: null, name: first.value });
  }
  return calls;
}

function routineBody(statement, closeArguments) {
  const afterArguments = statement.slice(closeArguments + 1);
  const masked = maskSql(afterArguments);
  for (const match of masked.matchAll(/\bAS\b/gi)) {
    let cursor = closeArguments + 1 + match.index + match[0].length;
    while (/\s/.test(statement[cursor] ?? '')) cursor += 1;
    const body = readSqlStringSequence(statement, cursor) ?? readDollarString(statement, cursor);
    if (body) return { certain: true, style: 'as_literal', value: body.value };
  }
  const bodyMatch = afterArguments.match(/\bRETURN\b([\s\S]*);\s*$/i);
  if (bodyMatch) return { certain: true, style: 'return', value: bodyMatch[1].trim() };
  const atomicBody = afterArguments.match(/\bBEGIN\s+ATOMIC\b([\s\S]*)\bEND\s*;\s*$/i);
  if (atomicBody) return { certain: true, style: 'atomic', value: atomicBody[1].trim() };
  return { certain: false, style: null, value: '' };
}

function bodyCharacteristics(body) {
  const masked = maskSql(body, { maskDollarBodies: false });
  return {
    catalog_ddl:
      /\b(?:CREATE|ALTER|DROP)\s+(?:AGGREGATE|CAST|DOMAIN|EVENT\s+TRIGGER|EXTENSION|FUNCTION|INDEX|MATERIALIZED\s+VIEW|OPERATOR|POLICY|PROCEDURE|ROLE|RULE|SCHEMA|SEQUENCE|TABLE|TRANSFORM|TRIGGER|TYPE|VIEW)\b/i.test(
        masked,
      ) ||
      /\b(?:GRANT|REVOKE|REFRESH\s+MATERIALIZED\s+VIEW|REASSIGN\s+OWNED|DROP\s+OWNED)\b/i.test(
        masked,
      ),
    dml: /\b(?:INSERT\s+INTO|DELETE\s+FROM|UPDATE\s+[^;]+?\s+SET\b|MERGE\s+INTO|TRUNCATE\b|COPY\b)/i.test(
      masked,
    ),
    dynamic_sql: /\bEXECUTE\b(?!\s+(?:FUNCTION|PROCEDURE)\b)/i.test(masked),
    exception_handler: /\bEXCEPTION\s+WHEN\b/i.test(masked),
    raises_exception: /\bRAISE\s+EXCEPTION\b/i.test(masked),
    raise_statement: /\bRAISE\b/i.test(masked),
    relation_reads: new RegExp(String.raw`\b(?:FROM|JOIN)\s+${SQL_IDENTIFIER}\s*\.`, 'i').test(
      masked,
    ),
    row_lock: /\bFOR\s+(?:UPDATE|NO\s+KEY\s+UPDATE|SHARE|KEY\s+SHARE)\b/i.test(masked),
    signaling_or_session_effect:
      /\b(?:LISTEN|NOTIFY|UNLISTEN|DISCARD\s+ALL|LOCK\s+TABLE|SET\s+(?:LOCAL|ROLE|SESSION|SESSION\s+AUTHORIZATION|TRANSACTION)|RESET\s+(?:ALL|ROLE|SESSION\s+AUTHORIZATION|[A-Za-z_]))\b/i.test(
        masked,
      ),
  };
}

export function parseRoutineDefinition(statement) {
  const masked = maskSql(statement.text);
  const header = masked.match(
    new RegExp(
      String.raw`^\s*CREATE\s+(OR\s+REPLACE\s+)?(FUNCTION|PROCEDURE)\s+(${SQL_QUALIFIED_NAME})\s*\(`,
      'i',
    ),
  );
  if (!header) return null;
  const opening = header.index + header[0].lastIndexOf('(');
  const closing = matchingParen(masked, opening);
  assert(
    closing >= 0,
    `${statement.path}:${statement.line} has an unterminated routine argument list`,
  );
  const name = parseQualifiedName(header[3]);
  const body = routineBody(statement.text, closing);
  const suffix = masked.slice(closing + 1);
  const returnType = suffix.match(
    /\bRETURNS\s+([\s\S]+?)(?=\s+(?:LANGUAGE|IMMUTABLE|STABLE|VOLATILE|SECURITY|SET|AS|RETURN|BEGIN)\b)/i,
  );
  const searchPathMatch = suffix.match(
    /\bSET\s+search_path\s*(?:=|TO)\s*([^\n\r]+?)(?=\s+(?:AS|RETURN|BEGIN)\b|$)/i,
  );
  return {
    argument_types: identityArgumentTypes(masked.slice(opening + 1, closing)),
    body_characteristics: bodyCharacteristics(body.value),
    body_extracted: body.certain,
    body_style: body.style,
    calls: routineCalls(body.value, { includeUnqualified: true }),
    definition_sha256: sha256(statement.text),
    kind: header[2].toLowerCase(),
    language: suffix.match(new RegExp(String.raw`\bLANGUAGE\s+(${SQL_IDENTIFIER})`, 'i'))?.[1]
      ? unquoteIdentifier(
          suffix.match(new RegExp(String.raw`\bLANGUAGE\s+(${SQL_IDENTIFIER})`, 'i'))[1],
        )
      : null,
    line: statement.line,
    migration: statement.path,
    name: name.name,
    or_replace: Boolean(header[1]),
    return_type: returnType ? canonicalType(returnType[1]) : null,
    schema: name.schema,
    search_path: searchPathMatch?.[1]?.replace(/\s+/g, '').toLowerCase() ?? null,
    security: suffix.match(/\bSECURITY\s+(INVOKER|DEFINER)\b/i)?.[1]?.toLowerCase() ?? 'invoker',
    volatility: suffix.match(/\b(IMMUTABLE|STABLE|VOLATILE)\b/i)?.[1]?.toLowerCase() ?? 'volatile',
  };
}

function routineKey(routine) {
  return `${routine.schema}.${routine.name}(${routine.argument_types.join(',')})/${routine.kind}`;
}

export function parseRoutineReferences(statement) {
  const masked = maskSql(statement.text);
  const header = masked.match(
    /^\s*(GRANT|REVOKE)\s+(?:ALL(?:\s+PRIVILEGES)?|EXECUTE)\s+ON\s+(FUNCTION|PROCEDURE)\s+/i,
  );
  if (!header) return [];
  const action = header[1].toLowerCase();
  const kind = header[2].toLowerCase();
  const tail = masked.slice(header[0].length);
  const direction = action === 'grant' ? 'TO' : 'FROM';
  const directionMatch = tail.match(new RegExp(String.raw`\s+${direction}\s+`, 'i'));
  assert(
    directionMatch,
    `${statement.path}:${statement.line} has an unparsed routine privilege statement`,
  );
  const targetsText = statement.text.slice(
    header[0].length,
    header[0].length + directionMatch.index,
  );
  const afterDirection = statement.text.slice(
    header[0].length + directionMatch.index + directionMatch[0].length,
  );
  const granteeText = afterDirection
    .replace(/;\s*$/, '')
    .replace(/\s+(?:WITH\s+GRANT\s+OPTION|CASCADE|RESTRICT)\s*$/i, '');
  const grantees = splitDelimited(granteeText).map((value) =>
    /^PUBLIC$/i.test(value) ? 'public' : unquoteIdentifier(value),
  );
  return splitDelimited(targetsText).flatMap((target) => {
    const targetMasked = maskSql(target);
    const match = targetMasked.match(new RegExp(String.raw`^\s*(${SQL_QUALIFIED_NAME})\s*\(`, 'i'));
    assert(match, `${statement.path}:${statement.line} has an unparsed routine privilege target`);
    const opening = match.index + match[0].lastIndexOf('(');
    const closing = matchingParen(targetMasked, opening);
    assert(
      closing >= 0 && !targetMasked.slice(closing + 1).trim(),
      `${statement.path}:${statement.line} has an unparsed routine privilege target`,
    );
    const name = parseQualifiedName(match[1]);
    return grantees.map((grantee) => ({
      action,
      argument_types: identityArgumentTypes(targetMasked.slice(opening + 1, closing)),
      grantee,
      kind,
      line: statement.line,
      migration: statement.path,
      name: name.name,
      schema: name.schema,
    }));
  });
}

export function parseTriggerDefinition(statement) {
  const masked = maskSql(statement.text);
  const eventMatch = masked.match(
    new RegExp(
      String.raw`^\s*CREATE\s+(OR\s+REPLACE\s+)?EVENT\s+TRIGGER\s+(${SQL_IDENTIFIER})\s+ON\s+(${SQL_IDENTIFIER})[\s\S]*?EXECUTE\s+(?:FUNCTION|PROCEDURE)\s+(${SQL_QUALIFIED_NAME})\s*\(`,
      'i',
    ),
  );
  if (eventMatch) {
    const invoked = parseQualifiedName(eventMatch[4]);
    return {
      definition_sha256: sha256(statement.text),
      event: unquoteIdentifier(eventMatch[3]),
      function: `${invoked.schema}.${invoked.name}()/function`,
      kind: 'event',
      line: statement.line,
      migration: statement.path,
      name: unquoteIdentifier(eventMatch[2]),
      or_replace: Boolean(eventMatch[1]),
    };
  }
  const match = masked.match(
    new RegExp(
      String.raw`^\s*CREATE\s+(OR\s+REPLACE\s+)?(CONSTRAINT\s+)?TRIGGER\s+(${SQL_IDENTIFIER})\s+([\s\S]*?)\bON\s+(${SQL_QUALIFIED_NAME})[\s\S]*?EXECUTE\s+(?:FUNCTION|PROCEDURE)\s+(${SQL_QUALIFIED_NAME})\s*\(`,
      'i',
    ),
  );
  if (!match) return null;
  const preOn = match[4];
  const eventMatches = [
    ...preOn.matchAll(
      new RegExp(
        String.raw`\b(INSERT|DELETE|TRUNCATE|UPDATE)(?:\s+OF\s+(${SQL_IDENTIFIER}(?:\s*,\s*${SQL_IDENTIFIER})*))?(?=\s+OR\s+|\s*$)`,
        'gi',
      ),
    ),
  ];
  const table = parseQualifiedName(match[5]);
  const invoked = parseQualifiedName(match[6]);
  return {
    definition_sha256: sha256(statement.text),
    events: eventMatches.map((event) => event[1].toLowerCase()),
    function: `${invoked.schema}.${invoked.name}()/function`,
    kind: match[2] ? 'constraint' : 'ordinary',
    level: /\bFOR\s+(?:EACH\s+)?STATEMENT\b/i.test(masked) ? 'statement' : 'row',
    line: statement.line,
    migration: statement.path,
    name: unquoteIdentifier(match[3]),
    or_replace: Boolean(match[1]),
    table: `${table.schema}.${table.name}`,
    timing: preOn
      .match(/\b(BEFORE|AFTER|INSTEAD\s+OF)\b/i)?.[1]
      ?.replace(/\s+/g, '_')
      .toLowerCase(),
    update_columns: eventMatches
      .filter((event) => event[1].toLowerCase() === 'update' && event[2])
      .flatMap((event) => splitDelimited(event[2]).map(unquoteIdentifier)),
  };
}

export function parsePolicyDefinition(statement) {
  const masked = maskSql(statement.text);
  const match = masked.match(
    new RegExp(
      String.raw`^\s*CREATE\s+POLICY\s+(${SQL_IDENTIFIER})\s+ON\s+(${SQL_QUALIFIED_NAME})`,
      'i',
    ),
  );
  if (!match) return null;
  const table = parseQualifiedName(match[2]);
  return {
    definition_sha256: sha256(statement.text),
    helpers: [
      ...new Set(
        routineCalls(statement.text)
          .filter((call) => call.schema === 'linex')
          .map((call) => `${call.schema}.${call.name}`),
      ),
    ].sort(),
    line: statement.line,
    migration: statement.path,
    name: unquoteIdentifier(match[1]),
    table: `${table.schema}.${table.name}`,
  };
}

function parsePolicyDrop(statement) {
  const masked = maskSql(statement.text);
  const match = masked.match(
    new RegExp(
      String.raw`^\s*DROP\s+POLICY\s+(?:IF\s+EXISTS\s+)?(${SQL_IDENTIFIER})\s+ON\s+(${SQL_QUALIFIED_NAME})`,
      'i',
    ),
  );
  if (!match) return null;
  const table = parseQualifiedName(match[2]);
  return {
    action: 'drop',
    line: statement.line,
    migration: statement.path,
    name: unquoteIdentifier(match[1]),
    table: `${table.schema}.${table.name}`,
  };
}

function readRustString(source, offset) {
  const raw = source.slice(offset).match(/^r(#{0,255})"/);
  if (raw) {
    const closing = `"${raw[1]}`;
    const contentStart = offset + raw[0].length;
    const contentEnd = source.indexOf(closing, contentStart);
    assert(contentEnd >= 0, `unterminated Rust raw string at line ${lineAt(source, offset)}`);
    return {
      end: contentEnd + closing.length,
      value: source.slice(contentStart, contentEnd),
    };
  }
  if (source[offset] !== '"') return null;
  let cursor = offset + 1;
  let value = '';
  while (cursor < source.length) {
    if (source[cursor] === '"') return { end: cursor + 1, value };
    if (source[cursor] !== '\\') {
      value += source[cursor];
      cursor += 1;
      continue;
    }
    if (source[cursor + 1] === '\n') {
      cursor += 2;
      while (/[ \t]/.test(source[cursor] ?? '')) cursor += 1;
      continue;
    }
    const escaped = source[cursor + 1];
    const replacements = { n: '\n', r: '\r', t: '\t', 0: '\0', '"': '"', "'": "'", '\\': '\\' };
    if (Object.hasOwn(replacements, escaped)) {
      value += replacements[escaped];
      cursor += 2;
      continue;
    }
    const hex = source.slice(cursor).match(/^\\x([0-9a-f]{2})/i);
    if (hex) {
      value += String.fromCodePoint(Number.parseInt(hex[1], 16));
      cursor += hex[0].length;
      continue;
    }
    const unicode = source.slice(cursor).match(/^\\u\{([0-9a-f_]{1,7})\}/i);
    if (unicode) {
      value += String.fromCodePoint(Number.parseInt(unicode[1].replaceAll('_', ''), 16));
      cursor += unicode[0].length;
      continue;
    }
    throw new Error(`unsupported Rust string escape at line ${lineAt(source, cursor)}`);
  }
  throw new Error(`unterminated Rust string at line ${lineAt(source, offset)}`);
}

export function extractRustStrings(source) {
  const strings = [];
  const masked = maskRust(source);
  let offset = 0;
  while (offset < source.length) {
    if (masked[offset] !== ' ') {
      offset += 1;
      continue;
    }
    const string = readRustString(source, offset);
    if (!string) {
      offset += 1;
      continue;
    }
    strings.push({ line: lineAt(source, offset), start: offset, value: string.value });
    offset = string.end;
  }
  return strings;
}

function maskRust(source) {
  let result = '';
  let offset = 0;
  let blockDepth = 0;
  let state = 'normal';
  const mask = (value) => value.replace(/[^\n]/g, ' ');
  while (offset < source.length) {
    if (state === 'line-comment') {
      const character = source[offset];
      result += character === '\n' ? '\n' : ' ';
      offset += 1;
      if (character === '\n') state = 'normal';
      continue;
    }
    if (state === 'block-comment') {
      if (source.startsWith('/*', offset)) {
        result += '  ';
        blockDepth += 1;
        offset += 2;
      } else if (source.startsWith('*/', offset)) {
        result += '  ';
        blockDepth -= 1;
        offset += 2;
        if (blockDepth === 0) state = 'normal';
      } else {
        result += source[offset] === '\n' ? '\n' : ' ';
        offset += 1;
      }
      continue;
    }
    if (source.startsWith('//', offset)) {
      result += '  ';
      state = 'line-comment';
      offset += 2;
      continue;
    }
    if (source.startsWith('/*', offset)) {
      result += '  ';
      state = 'block-comment';
      blockDepth = 1;
      offset += 2;
      continue;
    }
    const string = readRustString(source, offset);
    if (string) {
      result += mask(source.slice(offset, string.end));
      offset = string.end;
      continue;
    }
    if (source[offset] === "'") {
      const character = source.slice(offset).match(/^'(?:\\.|[^'\\\n])'/);
      if (character) {
        result += ' '.repeat(character[0].length);
        offset += character[0].length;
        continue;
      }
    }
    result += source[offset];
    offset += 1;
  }
  assert(state !== 'block-comment', 'unterminated Rust block comment');
  return result;
}

function matchingDelimiter(masked, opening, open = '(', close = ')') {
  let depth = 0;
  for (let offset = opening; offset < masked.length; offset += 1) {
    if (masked[offset] === open) depth += 1;
    if (masked[offset] === close) {
      depth -= 1;
      if (depth === 0) return offset;
    }
  }
  return -1;
}

function firstTopLevelArguments(source) {
  const masked = maskRust(source);
  const parts = [];
  let start = 0;
  const stack = [];
  const pairs = { '(': ')', '[': ']', '{': '}', '<': '>' };
  for (let offset = 0; offset < masked.length; offset += 1) {
    const character = masked[offset];
    if (Object.hasOwn(pairs, character)) stack.push(pairs[character]);
    else if (stack.at(-1) === character) stack.pop();
    else if (character === ',' && stack.length === 0) {
      parts.push(source.slice(start, offset).trim());
      start = offset + 1;
    }
  }
  parts.push(source.slice(start).trim());
  return parts;
}

function expressionDefinitions(source) {
  const masked = maskRust(source);
  const definitions = new Map();
  const pattern = /\b(?:const|static|let)\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\b/g;
  for (const match of masked.matchAll(pattern)) {
    let cursor = match.index + match[0].length;
    let depth = 0;
    while (cursor < masked.length) {
      const character = masked[cursor];
      if ('(<[{'.includes(character)) depth += 1;
      else if (')>]}'.includes(character)) depth -= 1;
      else if (character === '=' && depth === 0) break;
      else if (character === ';' && depth === 0) break;
      cursor += 1;
    }
    if (masked[cursor] !== '=') continue;
    const valueStart = cursor + 1;
    cursor = valueStart;
    depth = 0;
    while (cursor < masked.length) {
      const character = masked[cursor];
      if ('(<[{'.includes(character)) depth += 1;
      else if (')>]}'.includes(character)) depth -= 1;
      else if (character === ';' && depth === 0) break;
      cursor += 1;
    }
    if (masked[cursor] !== ';') continue;
    const values = definitions.get(match[1]) ?? [];
    values.push(source.slice(valueStart, cursor).trim());
    definitions.set(match[1], values);
  }
  return definitions;
}

function unwrapCallExpression(expression, name) {
  const masked = maskRust(expression);
  const match = masked.match(new RegExp(String.raw`^\s*${name}\s*!?\s*\(`));
  if (!match) return null;
  const opening = match.index + match[0].lastIndexOf('(');
  const closing = matchingDelimiter(masked, opening);
  if (closing < 0 || masked.slice(closing + 1).trim()) return null;
  return expression.slice(opening + 1, closing);
}

function resolveIncludedPath(sourcePath, pathValue) {
  if (sourcePath.startsWith('<')) return pathValue;
  return resolve(dirname(sourcePath), pathValue);
}

function resolveRustStringExpression(expression, context, resolving = new Set()) {
  let value = expression.trim();
  while (value.startsWith('&')) value = value.slice(1).trim();
  if (value.startsWith('(')) {
    const masked = maskRust(value);
    const closing = matchingDelimiter(masked, 0);
    if (closing === value.length - 1)
      return resolveRustStringExpression(value.slice(1, -1), context, resolving);
  }
  const literal = readRustString(value, 0);
  if (literal && !value.slice(literal.end).trim()) return literal.value;

  const concat = unwrapCallExpression(value, 'concat');
  if (concat !== null) {
    const parts = firstTopLevelArguments(concat).map((part) =>
      resolveRustStringExpression(part, context, resolving),
    );
    return parts.every((part) => part !== null) ? parts.join('') : null;
  }

  const include = unwrapCallExpression(value, 'include_str');
  if (include !== null) {
    const pathValue = resolveRustStringExpression(include, context, resolving);
    if (pathValue === null) return null;
    const includedPath = resolveIncludedPath(context.sourcePath, pathValue);
    if (context.includedFiles?.has(includedPath)) return context.includedFiles.get(includedPath);
    if (context.includedFiles?.has(pathValue)) return context.includedFiles.get(pathValue);
    assert(
      existsSync(includedPath),
      `${context.displayPath} includes missing SQL file ${pathValue}`,
    );
    return readFileSync(includedPath, 'utf8');
  }

  const safe = unwrapCallExpression(value, 'AssertSqlSafe');
  if (safe !== null) return resolveRustStringExpression(safe, context, resolving);

  const identifier = value.match(/^(?:[A-Za-z_][A-Za-z0-9_]*::)*([A-Za-z_][A-Za-z0-9_]*)$/);
  if (!identifier) return null;
  const name = identifier[1];
  const definitions = context.definitions.get(name);
  if (!definitions || definitions.length !== 1 || resolving.has(name)) return null;
  resolving.add(name);
  const resolved = resolveRustStringExpression(definitions[0], context, resolving);
  resolving.delete(name);
  return resolved;
}

const SQLX_ENTRY_POINTS = new Set([
  'query',
  'query_as',
  'query_as_unchecked',
  'query_as_with',
  'query_file',
  'query_file_as',
  'query_file_as_unchecked',
  'query_file_scalar',
  'query_file_scalar_unchecked',
  'query_file_unchecked',
  'query_scalar',
  'query_scalar_unchecked',
  'query_scalar_with',
  'query_unchecked',
  'query_with',
  'raw_sql',
]);

function sqlxInvocations(source, sourcePath, { includedFiles = null } = {}) {
  const masked = maskRust(source);
  assert(
    !/\b(?:use|extern\s+crate)\s+(?:::)?sqlx\s+as\b/.test(masked) &&
      !new RegExp(
        String.raw`\buse\s+(?:::)?sqlx\s*::\s*(?:\{[^}]*\b(?:${[...SQLX_ENTRY_POINTS].join('|')})\b|(?:${[...SQLX_ENTRY_POINTS].join('|')})\b)`,
      ).test(masked),
    `${sourcePath} must call SQLx query entry points through the sqlx:: namespace`,
  );
  const definitions = expressionDefinitions(source);
  const pattern = /\bsqlx\s*::\s*([A-Za-z_][A-Za-z0-9_]*)/g;
  const invocations = [];
  for (const match of masked.matchAll(pattern)) {
    const name = match[1];
    if (!SQLX_ENTRY_POINTS.has(name)) continue;
    let cursor = match.index + match[0].length;
    while (/\s/.test(masked[cursor] ?? '')) cursor += 1;
    let macro = false;
    if (masked[cursor] === '!') {
      macro = true;
      cursor += 1;
      while (/\s/.test(masked[cursor] ?? '')) cursor += 1;
    } else if (masked.slice(cursor).match(/^::\s*</)) {
      cursor += masked.slice(cursor).match(/^::\s*/)[0].length;
      const closing = matchingDelimiter(masked, cursor, '<', '>');
      assert(
        closing >= 0,
        `${sourcePath}:${lineAt(source, match.index)} has unclosed SQLx generics`,
      );
      cursor = closing + 1;
      while (/\s/.test(masked[cursor] ?? '')) cursor += 1;
    }
    if (masked[cursor] !== '(') continue;
    const closing = matchingDelimiter(masked, cursor);
    assert(closing >= 0, `${sourcePath}:${lineAt(source, match.index)} has an unclosed SQLx call`);
    const args = firstTopLevelArguments(source.slice(cursor + 1, closing));
    const typedMacro = macro && (name.startsWith('query_as') || name.startsWith('query_file_as'));
    const sqlArgument = args[typedMacro ? 1 : 0];
    assert(sqlArgument, `${sourcePath}:${lineAt(source, match.index)} has no SQLx SQL argument`);
    const context = {
      definitions,
      displayPath: sourcePath,
      includedFiles,
      sourcePath: sourcePath.startsWith('<') ? sourcePath : resolve(root, sourcePath),
    };
    let sql = resolveRustStringExpression(sqlArgument, context);
    if (sql !== null && name.startsWith('query_file')) {
      const filePath = resolveIncludedPath(context.sourcePath, sql);
      if (includedFiles?.has(filePath)) sql = includedFiles.get(filePath);
      else if (includedFiles?.has(sql)) sql = includedFiles.get(sql);
      else {
        assert(existsSync(filePath), `${sourcePath} references missing SQLx query file ${sql}`);
        sql = readFileSync(filePath, 'utf8');
      }
    }
    invocations.push({
      line: lineAt(source, match.index),
      resolved: sql !== null,
      sql,
    });
  }
  return invocations;
}

function callCounts(calls) {
  const counts = {};
  for (const call of calls) {
    const name = call.schema === 'linex' ? call.name : `${call.schema}.${call.name}`;
    counts[name] = (counts[name] ?? 0) + 1;
  }
  return counts;
}

export function rustRoutineCallSites(
  source,
  sourcePath,
  classification = 'production',
  knownRoutineNames = null,
  options = {},
) {
  const known = knownRoutineNames ? new Set(knownRoutineNames) : new Set();
  return sqlxInvocations(source, sourcePath, options).flatMap((invocation) => {
    if (!invocation.resolved) {
      assert(
        classification !== 'production',
        `${sourcePath}:${invocation.line} passes unresolved dynamic SQL to SQLx`,
      );
      return [];
    }
    const calls = routineCalls(invocation.sql, { knownNames: known }).filter((call) => {
      if (call.schema === 'pg_catalog') return false;
      if (classification === 'production') return call.schema !== null;
      return call.schema === 'linex' && known.has(call.name);
    });
    const counts = callCounts(calls);
    return Object.keys(counts).length
      ? [
          {
            calls: counts,
            classification,
            line: invocation.line,
            path: sourcePath,
            sql_sha256: sha256(invocation.sql),
          },
        ]
      : [];
  });
}

export function validateProductionRustSource(
  source,
  sourcePath,
  { knownRoutineNames = [], rlsCandidateNames = [], includedFiles = null } = {},
) {
  const candidates = new Set(rlsCandidateNames);
  const callSites = rustRoutineCallSites(source, sourcePath, 'production', knownRoutineNames, {
    includedFiles:
      includedFiles && !(includedFiles instanceof Map)
        ? new Map(Object.entries(includedFiles))
        : includedFiles,
  });
  for (const callSite of callSites) {
    const calls = Object.keys(callSite.calls);
    const rlsCall = calls.find((name) => candidates.has(name));
    if (rlsCall) throw new Error(`${sourcePath}:${callSite.line} calls RLS-only helper ${rlsCall}`);
    throw new Error(
      `${sourcePath}:${callSite.line} calls user-defined PostgreSQL routine ${calls[0]}`,
    );
  }
}

function rejectUnmodeledCatalogChange(statement) {
  const masked = maskSql(statement.text);
  const location = `${statement.path}:${statement.line}`;
  if (
    /^\s*ALTER\s+(?:FUNCTION|PROCEDURE|ROUTINE|POLICY|TRIGGER|EVENT\s+TRIGGER)\b/i.test(masked) ||
    (/^\s*ALTER\s+TABLE\b/i.test(masked) && /\b(?:ENABLE|DISABLE)\s+TRIGGER\b/i.test(masked))
  ) {
    throw new Error(`${location} contains an unmodeled catalog mutation`);
  }
  if (
    /^\s*ALTER\s+DEFAULT\s+PRIVILEGES\b/i.test(masked) &&
    /\b(?:FUNCTIONS|ROUTINES)\b/i.test(masked)
  ) {
    throw new Error(`${location} contains unmodeled default routine privileges`);
  }
  if (
    /^\s*(?:GRANT|REVOKE)\b/i.test(masked) &&
    /\bON\s+ALL\s+(?:FUNCTIONS|PROCEDURES|ROUTINES)\s+IN\s+SCHEMA\b/i.test(masked)
  ) {
    throw new Error(`${location} contains unmodeled schema-wide routine privileges`);
  }
  if (/^\s*(?:GRANT|REVOKE)\b/i.test(masked) && /\bON\s+ROUTINE\b/i.test(masked)) {
    throw new Error(`${location} contains unmodeled polymorphic routine privileges`);
  }
  if (/^\s*DROP\s+(?:FUNCTION|PROCEDURE|ROUTINE|TRIGGER|EVENT\s+TRIGGER)\b/i.test(masked)) {
    throw new Error(`${location} contains an unmodeled routine or trigger removal`);
  }
  if (/^\s*(?:REASSIGN|DROP)\s+OWNED\b/i.test(masked)) {
    throw new Error(`${location} contains an unmodeled ownership-wide catalog mutation`);
  }
  if (/^\s*CREATE\s+(?:AGGREGATE|OPERATOR)\b/i.test(masked)) {
    throw new Error(`${location} creates unmodeled database-callable behavior`);
  }
}

function proceduralBody(statement) {
  const masked = maskSql(statement.text);
  if (!/^\s*DO\b/i.test(masked)) return null;
  for (let offset = masked.search(/\bDO\b/i) + 2; offset < statement.text.length; offset += 1) {
    const body = readSqlString(statement.text, offset) ?? readDollarString(statement.text, offset);
    if (body) return body.value;
  }
  return null;
}

function validateNoDynamicDdl(statement, routine) {
  const body = routine ? null : proceduralBody(statement);
  if (body !== null && /\bEXECUTE\b/i.test(maskSql(body, { maskDollarBodies: false }))) {
    throw new Error(
      `${statement.path}:${statement.line} contains dynamic SQL in a procedural block`,
    );
  }
  if (routine?.body_characteristics.dynamic_sql) {
    throw new Error(`${statement.path}:${statement.line} contains dynamic SQL in a stored routine`);
  }
}

function helperNames(allowedRoutines) {
  return new Set(
    allowedRoutines
      .filter((routine) => routine.helper_contract)
      .map((routine) =>
        routine.identity.slice(routine.identity.indexOf('.') + 1, routine.identity.indexOf('(')),
      ),
  );
}

function validateHelperDefinition(routine, identity, contract) {
  assert(
    routine.body_extracted,
    `${routine.migration}:${routine.line} ${identity} has an unrecognized routine body`,
  );
  assert(
    routine.search_path === contract.search_path,
    `${routine.migration}:${routine.line} ${identity} lacks required safe search_path`,
  );
  assert(
    !routine.body_characteristics.dml,
    `${routine.migration}:${routine.line} ${identity} contains forbidden helper DML`,
  );
  assert(
    !routine.body_characteristics.dynamic_sql,
    `${routine.migration}:${routine.line} ${identity} contains forbidden helper dynamic SQL`,
  );
  assert(
    !routine.body_characteristics.catalog_ddl,
    `${routine.migration}:${routine.line} ${identity} contains forbidden helper catalog DDL`,
  );
  assert(
    !routine.body_characteristics.row_lock,
    `${routine.migration}:${routine.line} ${identity} contains a forbidden helper row lock`,
  );
  assert(
    !routine.body_characteristics.signaling_or_session_effect,
    `${routine.migration}:${routine.line} ${identity} contains a forbidden helper signaling or session effect`,
  );
  assert(
    !routine.body_characteristics.raise_statement,
    `${routine.migration}:${routine.line} ${identity} contains a forbidden helper RAISE statement`,
  );
  assert(
    !routine.body_characteristics.exception_handler || contract.allow_exception_handler === true,
    `${routine.migration}:${routine.line} ${identity} contains a non-reviewed helper exception handler`,
  );
  for (const attribute of ['language', 'return_type', 'security', 'volatility']) {
    if (contract[attribute] === undefined) continue;
    assert(
      routine[attribute] === contract[attribute],
      `${routine.migration}:${routine.line} ${identity} has ${attribute}=${routine[attribute]}, expected ${contract[attribute]}`,
    );
  }
  const allowedHelpers = new Set(
    contract.allowed_helper_calls ?? contract.allowed_routine_calls ?? [],
  );
  const allowedBuiltins = new Set(contract.allowed_builtin_calls ?? []);
  for (const call of routine.calls) {
    if (call.schema === 'linex') {
      assert(
        allowedHelpers.has(call.name),
        `${routine.migration}:${routine.line} ${identity} calls non-reviewed RLS helper linex.${call.name}`,
      );
      continue;
    }
    const builtin = `pg_catalog.${call.name}`;
    if (call.schema === 'pg_catalog' || call.schema === null) {
      assert(
        allowedBuiltins.has(builtin),
        `${routine.migration}:${routine.line} ${identity} calls non-reviewed PostgreSQL builtin ${builtin}`,
      );
      continue;
    }
    throw new Error(
      `${routine.migration}:${routine.line} ${identity} calls non-RLS routine ${call.schema}.${call.name}`,
    );
  }
}

function validateStatementHelperUse(statement, routine, policy, candidateNames, temporaryCalls) {
  if (routine) {
    if (candidateNames.has(routine.name)) return;
    const allowed = new Set(temporaryCalls.get(routineKey(routine)) ?? []);
    const forbidden = routine.calls.find(
      (call) => call.schema === 'linex' && candidateNames.has(call.name) && !allowed.has(call.name),
    );
    assert(
      !forbidden,
      `${statement.path}:${statement.line} ${routineKey(routine)} has non-approved temporary helper call linex.${forbidden?.name}`,
    );
    return;
  }
  if (policy) {
    const forbidden = routineCalls(statement.text).find(
      (call) => call.schema === 'linex' && !candidateNames.has(call.name),
    );
    assert(
      !forbidden,
      `${statement.path}:${statement.line} RLS policy calls non-helper routine linex.${forbidden?.name}`,
    );
    return;
  }
  if (parseRoutineReferences(statement).length) return;
  const forbidden = routineCalls(statement.text, { knownNames: candidateNames }).find(
    (call) => call.schema === 'linex' && candidateNames.has(call.name),
  );
  assert(
    !forbidden,
    `${statement.path}:${statement.line} uses RLS helper linex.${forbidden?.name} outside a policy`,
  );
}

function parseMigrationSources(sources) {
  const records = [];
  const routines = [];
  const triggers = [];
  const policies = [];
  const policyDrops = [];
  const grants = [];
  for (const { path, source } of sources) {
    for (const statement of splitSqlStatements(source, path)) {
      rejectUnmodeledCatalogChange(statement);
      const routine = parseRoutineDefinition(statement);
      const trigger = parseTriggerDefinition(statement);
      const policy = parsePolicyDefinition(statement);
      const policyDrop = parsePolicyDrop(statement);
      const references = parseRoutineReferences(statement);
      validateNoDynamicDdl(statement, routine);
      const masked = maskSql(statement.text);
      if (/^\s*CREATE\s+(?:OR\s+REPLACE\s+)?(?:FUNCTION|PROCEDURE)\b/i.test(masked)) {
        assert(routine, `${path}:${statement.line} has an unparsed routine definition`);
      }
      if (/^\s*CREATE\s+(?:OR\s+REPLACE\s+)?(?:(?:CONSTRAINT|EVENT)\s+)?TRIGGER\b/i.test(masked)) {
        assert(trigger, `${path}:${statement.line} has an unparsed trigger definition`);
      }
      if (/^\s*CREATE\s+POLICY\b/i.test(masked)) {
        assert(policy, `${path}:${statement.line} has an unparsed policy definition`);
      }
      if (/^\s*DROP\s+POLICY\b/i.test(masked)) {
        assert(policyDrop, `${path}:${statement.line} has an unparsed policy removal`);
      }
      if (
        /^\s*(?:GRANT|REVOKE)\b/i.test(masked) &&
        /\bON\s+(?:FUNCTION|PROCEDURE)\b/i.test(masked) &&
        references.length === 0
      ) {
        throw new Error(`${path}:${statement.line} has an unmodeled routine privilege statement`);
      }
      if (routine) routines.push(routine);
      if (trigger) triggers.push(trigger);
      if (policy) policies.push(policy);
      if (policyDrop) policyDrops.push(policyDrop);
      grants.push(...references);
      records.push({ grants: references, policy, policyDrop, routine, statement, trigger });
    }
  }
  return { grants, policies, policyDrops, records, routines, triggers };
}

function finalPolicies(records) {
  const current = new Map();
  for (const record of records) {
    if (record.policy) current.set(`${record.policy.table}.${record.policy.name}`, record.policy);
    if (record.policyDrop) current.delete(`${record.policyDrop.table}.${record.policyDrop.name}`);
  }
  return [...current.values()];
}

export function validateMigrationPolicy(
  sources,
  { allowedRoutines = [], allowedTriggers = [], temporaryRoutineHelperCalls = {} } = {},
) {
  const observed = parseMigrationSources(sources);
  const contracts = new Map(allowedRoutines.map((routine) => [routine.identity, routine]));
  const occurrences = new Map();
  const candidates = helperNames(allowedRoutines);
  const temporaryCalls = new Map(Object.entries(temporaryRoutineHelperCalls));
  for (const routine of observed.routines) {
    const identity = routineKey(routine);
    const contract = contracts.get(identity);
    assert(
      contract,
      `${routine.migration}:${routine.line} defines non-allowlisted routine ${identity}`,
    );
    occurrences.set(identity, (occurrences.get(identity) ?? 0) + 1);
    assert(
      occurrences.get(identity) <= (contract.maximum_definitions ?? 1),
      `${routine.migration}:${routine.line} adds replacement definition ${identity}`,
    );
    if (contract.helper_contract)
      validateHelperDefinition(routine, identity, contract.helper_contract);
  }
  const allowedTriggerNames = new Set(allowedTriggers);
  for (const trigger of observed.triggers) {
    assert(
      allowedTriggerNames.has(trigger.name),
      `${trigger.migration}:${trigger.line} defines non-allowlisted ${trigger.kind} trigger ${trigger.name}`,
    );
  }
  for (const record of observed.records) {
    validateStatementHelperUse(
      record.statement,
      record.routine,
      record.policy,
      candidates,
      temporaryCalls,
    );
  }
  return {
    final_policies: finalPolicies(observed.records),
    routines: observed.routines,
    triggers: observed.triggers,
  };
}

function nestedFiles(directory, predicate) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return nestedFiles(path, predicate);
    return entry.isFile() && predicate(path) ? [path] : [];
  });
}

function includedRustPaths(source, absolutePath, displayPath) {
  const masked = maskRust(source);
  const definitions = expressionDefinitions(source);
  const paths = [];
  for (const match of masked.matchAll(/\binclude\s*!\s*\(/g)) {
    const opening = match.index + match[0].lastIndexOf('(');
    const closing = matchingDelimiter(masked, opening);
    assert(closing >= 0, `${displayPath}:${lineAt(source, match.index)} has an unclosed include!`);
    const expression = source.slice(opening + 1, closing);
    const included = resolveRustStringExpression(expression, {
      definitions,
      displayPath,
      includedFiles: null,
      sourcePath: absolutePath,
    });
    assert(
      included !== null,
      `${displayPath}:${lineAt(source, match.index)} uses an unresolved include! path`,
    );
    paths.push(resolve(dirname(absolutePath), included));
  }
  for (const string of extractRustStrings(source)) {
    const prefix = masked.slice(Math.max(0, string.start - 80), string.start);
    const literal = readRustString(source, string.start);
    const suffix = masked.slice(literal.end, literal.end + 80);
    if (/#\s*\[\s*path\s*=\s*$/.test(prefix) && /^\s*\]\s*mod\b/.test(suffix)) {
      paths.push(resolve(dirname(absolutePath), string.value));
    }
  }
  return paths;
}

function compiledRustSources(policy) {
  const initial = policy.scope.production_rust_roots
    .flatMap((rustRoot) => nestedFiles(join(root, rustRoot), (path) => path.endsWith('.rs')))
    .map((absolutePath) => ({
      absolutePath,
      classification:
        policy.scope.test_only_rust_files.includes(relative(root, absolutePath)) ||
        /\/tests\//.test(relative(root, absolutePath))
          ? 'test'
          : 'production',
    }));
  const queue = [...initial];
  const sources = [];
  const visited = new Set();
  while (queue.length) {
    const next = queue.shift();
    const key = `${next.classification}:${next.absolutePath}`;
    if (visited.has(key)) continue;
    visited.add(key);
    assert(
      next.absolutePath === root || next.absolutePath.startsWith(`${root}/`),
      `${relative(root, next.absolutePath)} includes Rust source outside the repository`,
    );
    assert(
      existsSync(next.absolutePath) && statSync(next.absolutePath).isFile(),
      `${relative(root, next.absolutePath)} is a missing included Rust source`,
    );
    const source = readFileSync(next.absolutePath, 'utf8');
    const path = relative(root, next.absolutePath);
    sources.push({ ...next, path, source });
    for (const includedPath of includedRustPaths(source, next.absolutePath, path)) {
      queue.push({ absolutePath: includedPath, classification: next.classification });
    }
  }
  return sources;
}

export function validateProductionRustFile(entryPath, options = {}) {
  const queue = [resolve(entryPath)];
  const visited = new Set();
  while (queue.length) {
    const absolutePath = queue.shift();
    if (visited.has(absolutePath)) continue;
    visited.add(absolutePath);
    assert(
      existsSync(absolutePath) && statSync(absolutePath).isFile(),
      `${absolutePath} is a missing included Rust source`,
    );
    const source = readFileSync(absolutePath, 'utf8');
    validateProductionRustSource(source, absolutePath, options);
    queue.push(...includedRustPaths(source, absolutePath, absolutePath));
  }
}

function readEcmaString(source, offset) {
  const quote = source[offset];
  if (!['"', "'", '`'].includes(quote)) return null;
  let cursor = offset + 1;
  let value = '';
  while (cursor < source.length) {
    if (source[cursor] === quote) return { end: cursor + 1, value };
    if (source[cursor] === '\\') {
      assert(
        source[cursor + 1] !== undefined,
        `unterminated JavaScript string at line ${lineAt(source, offset)}`,
      );
      value += source.slice(cursor, cursor + 2);
      cursor += 2;
      continue;
    }
    value += source[cursor];
    cursor += 1;
  }
  throw new Error(`unterminated JavaScript string at line ${lineAt(source, offset)}`);
}

function extractEcmaStrings(source) {
  const strings = [];
  let offset = 0;
  let state = 'normal';
  let blockDepth = 0;
  while (offset < source.length) {
    if (state === 'line-comment') {
      if (source[offset] === '\n') state = 'normal';
      offset += 1;
      continue;
    }
    if (state === 'block-comment') {
      if (source.startsWith('/*', offset)) {
        blockDepth += 1;
        offset += 2;
      } else if (source.startsWith('*/', offset)) {
        blockDepth -= 1;
        offset += 2;
        if (blockDepth === 0) state = 'normal';
      } else offset += 1;
      continue;
    }
    if (source.startsWith('//', offset)) {
      state = 'line-comment';
      offset += 2;
      continue;
    }
    if (source.startsWith('/*', offset)) {
      state = 'block-comment';
      blockDepth = 1;
      offset += 2;
      continue;
    }
    const string = readEcmaString(source, offset);
    if (string) {
      strings.push({ line: lineAt(source, offset), value: string.value });
      offset = string.end;
    } else offset += 1;
  }
  return strings;
}

export function catalogReferenceSites(source, sourcePath, identities, language = 'rust') {
  const names = new Map();
  for (const identity of identities) {
    const name = identity.slice(identity.indexOf('.') + 1, identity.indexOf('('));
    const values = names.get(name) ?? [];
    values.push(identity);
    names.set(name, values);
  }
  const strings = language === 'rust' ? extractRustStrings(source) : extractEcmaStrings(source);
  return strings.flatMap((string) => {
    const references = {};
    for (const [name, matchingIdentities] of names) {
      const count = [
        ...string.value.matchAll(new RegExp(`(?<![A-Za-z0-9_$])${name}(?![A-Za-z0-9_$])`, 'g')),
      ].length;
      if (count === 0) continue;
      for (const identity of matchingIdentities) references[identity] = count;
    }
    return Object.keys(references).length
      ? [{ line: string.line, path: sourcePath, references, text_sha256: sha256(string.value) }]
      : [];
  });
}

function migrationVersion(path) {
  return Number(path.match(/(?:^|\/)(\d{14})_[^/]+\.sql$/)?.[1]);
}

function definitionRecord(definition) {
  return {
    argument_types: definition.argument_types,
    body_characteristics: definition.body_characteristics,
    body_extracted: definition.body_extracted,
    body_style: definition.body_style,
    calls: definition.calls,
    definition_sha256: definition.definition_sha256,
    kind: definition.kind,
    language: definition.language,
    migration: definition.migration,
    name: definition.name,
    or_replace: definition.or_replace,
    return_type: definition.return_type,
    schema: definition.schema,
    search_path: definition.search_path,
    security: definition.security,
    version: definition.version,
    volatility: definition.volatility,
  };
}

function triggerRecord(trigger) {
  const record = {
    definition_sha256: trigger.definition_sha256,
    function: trigger.function,
    kind: trigger.kind,
    migration: trigger.migration,
    name: trigger.name,
    or_replace: trigger.or_replace,
    version: trigger.version,
  };
  if (trigger.kind === 'event') record.event = trigger.event;
  else {
    record.events = trigger.events;
    record.level = trigger.level;
    record.table = trigger.table;
    record.timing = trigger.timing;
    record.update_columns = trigger.update_columns;
  }
  return record;
}

function policyRecord(policy) {
  return {
    definition_sha256: policy.definition_sha256,
    helpers: policy.helpers,
    migration: policy.migration,
    name: policy.name,
    table: policy.table,
    version: policy.version,
  };
}

function policyDropRecord(policy) {
  return {
    action: policy.action,
    migration: policy.migration,
    name: policy.name,
    table: policy.table,
    version: policy.version,
  };
}

function grantRecord(grant) {
  return {
    action: grant.action,
    argument_types: grant.argument_types,
    grantee: grant.grantee,
    kind: grant.kind,
    migration: grant.migration,
    name: grant.name,
    schema: grant.schema,
    version: grant.version,
  };
}

function rustCallRecord(callSite, policy) {
  const policyKey = rustCallPolicyKey(callSite, policy);
  const dispositionDetail = policyKey.split('|')[1];
  assert(dispositionDetail !== 'unapproved_call', `${callSite.path} has no M2R disposition`);
  return {
    calls: callSite.calls,
    classification: callSite.classification,
    disposition: 'remove_in_m2r',
    disposition_detail: dispositionDetail,
    path: callSite.path,
    sql_sha256: callSite.sql_sha256,
  };
}

function validatePolicyShape(policy) {
  assert(policy.version === 1, 'PostgreSQL boundary policy version must be 1');
  assert(policy.authority === 'ADR-0016', 'PostgreSQL boundary policy must derive from ADR-0016');
  assert(
    sha256(JSON.stringify(stable(policy))) === ADR_0016_POLICY_SHA256,
    'PostgreSQL boundary policy does not match the fixed ADR-0016 enforcement anchor',
  );
  assert(
    JSON.stringify(policy.scope.migration_versions) === JSON.stringify([1, 2, 3, 4, 5, 6, 7, 8]),
    'PostgreSQL boundary policy must retain the ADR-0016 migration baseline',
  );
  assert(
    JSON.stringify(policy.scope.production_rust_roots) === JSON.stringify(['crates']),
    'PostgreSQL boundary policy must scan the complete crates tree',
  );
  const candidateIdentities = policy.rls_helper_maximum.map((helper) => helper.identity);
  assert(
    new Set(candidateIdentities).size === candidateIdentities.length,
    'RLS helper maximum identities must be unique',
  );
  const debtIdentities = Object.keys(policy.temporary_debt.routine_maximum_definitions);
  assert(
    !debtIdentities.some((identity) => candidateIdentities.includes(identity)),
    'temporary debt and RLS helper identities must not overlap',
  );
  for (const helper of policy.rls_helper_maximum) {
    assert(
      helper.maximum_definitions > 0,
      `${helper.identity} must have a positive definition maximum`,
    );
    assert(
      helper.search_path === 'pg_catalog',
      `${helper.identity} must use search_path=pg_catalog`,
    );
    assert(
      helper.security !== 'definer' || helper.security_definer_necessity,
      `${helper.identity} SECURITY DEFINER requires documented necessity`,
    );
    assert(helper.return_type, `${helper.identity} must fix its return type`);
    assert(
      helper.allow_exception_handler !== true || helper.exception_handler_necessity,
      `${helper.identity} exception handling requires documented necessity`,
    );
  }
  for (const path of policy.scope.test_only_rust_files) {
    const moduleName = basename(path, '.rs');
    const parentModule = join(root, dirname(path), 'lib.rs');
    const declaration = readFileSync(parentModule, 'utf8');
    assert(
      new RegExp(`#\\s*\\[\\s*cfg\\s*\\(\\s*test\\s*\\)\\s*\\]\\s*mod\\s+${moduleName}\\s*;`).test(
        declaration,
      ),
      `${path} may be test-only only when its parent has #[cfg(test)] mod ${moduleName};`,
    );
  }
}

function candidateNameSet(policy) {
  return new Set(
    policy.rls_helper_maximum.map((helper) =>
      helper.identity.slice(helper.identity.indexOf('.') + 1, helper.identity.indexOf('(')),
    ),
  );
}

function rustCallPolicyKey(callSite, policy) {
  const candidates = candidateNameSet(policy);
  const debt = new Set(
    Object.keys(policy.temporary_debt.routine_maximum_definitions).map((identity) =>
      identity.slice(identity.indexOf('.') + 1, identity.indexOf('(')),
    ),
  );
  const names = Object.keys(callSite.calls);
  const isCandidate = names.every((name) => candidates.has(name));
  const isDebt = names.every((name) => debt.has(name));
  const debtKind = isCandidate
    ? callSite.classification === 'production'
      ? 'readiness_direct_rls_call'
      : 'test_direct_rls_call'
    : isDebt
      ? callSite.classification === 'production'
        ? 'production_legacy_call'
        : 'test_direct_legacy_call'
      : 'unapproved_call';
  const calls = Object.entries(callSite.calls)
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([name, count]) => `${name}=${count}`)
    .join(',');
  return [callSite.classification, debtKind, callSite.path, callSite.sql_sha256, calls].join('|');
}

export function validateRustDebtMaximum(callSites, policy) {
  assertMultisetSubset(
    callSites.map((callSite) => rustCallPolicyKey(callSite, policy)),
    policy.temporary_debt.rust_call_site_maximum,
    'Rust routine call site',
  );
}

export function validateM2rRetiredDebtMaximum(
  { routines, rust_calls: rustCalls, triggers },
  policy,
) {
  const debtIdentities = new Set(Object.keys(policy.temporary_debt.routine_maximum_definitions));
  assertMultisetSubset(
    routines
      .filter((routine) => debtIdentities.has(routineKey(routine)))
      .map((routine) => `${routineKey(routine)}|${routine.definition_sha256}`),
    policy.temporary_debt.routine_definition_maximum,
    'temporary routine definition',
  );
  assertMultisetSubset(
    triggers.map((trigger) => `${trigger.name}|${trigger.definition_sha256}`),
    policy.temporary_debt.trigger_definition_maximum,
    'temporary trigger definition',
  );
  validateRustDebtMaximum(rustCalls, policy);
}

export function validateM2rFinalState({ routines, rust_calls: rustCalls, triggers }) {
  const actualCounts = new Map();
  const latest = new Map();
  for (const routine of routines) {
    const identity = routineKey(routine);
    assert(
      M2R_FINAL_ROUTINE_DEFINITION_COUNTS.has(identity),
      `${routine.migration}:${routine.line} defines a routine outside the fixed M2R final RLS-helper set: ${identity}`,
    );
    actualCounts.set(identity, (actualCounts.get(identity) ?? 0) + 1);
    latest.set(identity, routine);
  }
  compareRecords(
    [...actualCounts],
    [...M2R_FINAL_ROUTINE_DEFINITION_COUNTS],
    'fixed M2R final routine definition counts',
  );
  const finalSecurityModes = [...latest].map(([identity, routine]) => [identity, routine.security]);
  compareRecords(
    finalSecurityModes,
    [...M2R_FINAL_ROUTINE_DEFINITION_COUNTS.keys()].map((identity) => [
      identity,
      identity === 'linex.context_user_is_active()/function' ? 'definer' : 'invoker',
    ]),
    'fixed M2R final helper security modes',
  );
  assert(
    triggers.length === 0,
    `${triggers[0]?.migration}:${triggers[0]?.line} reintroduces a trigger after the fixed M2R final boundary`,
  );
  assert(
    rustCalls.length === 0,
    `${rustCalls[0]?.path} directly calls a PostgreSQL routine after the fixed M2R final boundary`,
  );
}

function validateAuthority(observed, policy) {
  validatePolicyShape(policy);
  const candidates = new Map(policy.rls_helper_maximum.map((helper) => [helper.identity, helper]));
  const candidateNames = candidateNameSet(policy);
  const debtMaximum = new Map(Object.entries(policy.temporary_debt.routine_maximum_definitions));
  const allowedIdentities = new Set([...candidates.keys(), ...debtMaximum.keys()]);
  const occurrences = new Map();
  const latest = new Map();
  for (const routine of observed.routines) {
    const identity = routineKey(routine);
    assert(
      allowedIdentities.has(identity),
      `${routine.migration}:${routine.line} defines non-allowlisted routine ${identity}`,
    );
    occurrences.set(identity, (occurrences.get(identity) ?? 0) + 1);
    const maximum = candidates.get(identity)?.maximum_definitions ?? debtMaximum.get(identity);
    assert(
      occurrences.get(identity) <= maximum,
      `${routine.migration}:${routine.line} exceeds the fixed definition maximum for ${identity}`,
    );
    latest.set(identity, routine);
    const helper = candidates.get(identity);
    if (helper) {
      validateHelperDefinition(routine, identity, {
        allow_exception_handler: helper.allow_exception_handler,
        allowed_builtin_calls: helper.allowed_builtin_calls,
        allowed_helper_calls: helper.allowed_helper_calls,
        search_path: helper.search_path,
      });
    }
  }

  assertMultisetSubset(
    observed.records
      .filter((record) => /^\s*DO\b/i.test(maskSql(record.statement.text)))
      .map((record) => `${record.statement.path}|${sha256(record.statement.text)}`),
    policy.temporary_debt.procedural_block_maximum,
    'procedural migration block',
  );

  for (const [identity, helper] of candidates) {
    const definition = latest.get(identity);
    if (!definition) continue;
    validateHelperDefinition(definition, identity, helper);
  }

  const triggerCounts = new Map();
  for (const trigger of observed.triggers) {
    const maximum = policy.temporary_debt.trigger_maximum_occurrences[trigger.name];
    assert(
      maximum,
      `${trigger.migration}:${trigger.line} defines non-allowlisted ${trigger.kind} trigger ${trigger.name}`,
    );
    triggerCounts.set(trigger.name, (triggerCounts.get(trigger.name) ?? 0) + 1);
    assert(
      triggerCounts.get(trigger.name) <= maximum,
      `${trigger.migration}:${trigger.line} exceeds the fixed trigger maximum for ${trigger.name}`,
    );
  }
  validateM2rRetiredDebtMaximum(observed, policy);

  const temporaryCalls = new Map(Object.entries(policy.temporary_debt.routine_helper_calls));
  for (const record of observed.records) {
    validateStatementHelperUse(
      record.statement,
      record.routine,
      record.policy,
      candidateNames,
      temporaryCalls,
    );
  }

  const privileges = new Map();
  for (const routine of observed.routines) {
    const identity = routineKey(routine);
    if (!privileges.has(identity)) privileges.set(identity, new Set(['public']));
  }
  for (const reference of observed.grants) {
    const identity = routineKey(reference);
    const granted = privileges.get(identity);
    assert(
      granted,
      `${reference.migration}:${reference.line} changes privileges for unknown routine ${identity}`,
    );
    if (reference.action === 'grant') granted.add(reference.grantee);
    else granted.delete(reference.grantee);
  }
  for (const [identity, actualSet] of privileges) {
    assert(!actualSet.has('public'), `${identity} must revoke PUBLIC EXECUTE`);
    const actual = [...actualSet].sort();
    const helper = candidates.get(identity);
    if (helper) {
      compareRecords(actual, helper.execute_grants, `${identity} fixed helper EXECUTE grants`);
      continue;
    }
    const maximum = policy.temporary_debt.routine_execute_grant_maximum[identity] ?? [];
    assertMultisetSubset(actual, maximum, `${identity} temporary EXECUTE grant`);
  }

  validateM2rFinalState(observed);
}

export function observeRepository(policy = null) {
  const effectivePolicy = policy ?? JSON.parse(readFileSync(policyPath, 'utf8'));
  validatePolicyShape(effectivePolicy);
  const migrationPaths = nestedFiles(join(root, 'migrations'), (path) => path.endsWith('.sql'))
    .map((path) => relative(root, path))
    .sort();
  const versions = migrationPaths.map(migrationVersion).filter((version) => version <= 8);
  assert(
    JSON.stringify(versions) === JSON.stringify(effectivePolicy.scope.migration_versions),
    'migrations 1-8 must remain present exactly once',
  );
  const migrationSources = migrationPaths.map((path) => ({
    path,
    source: readFileSync(join(root, path), 'utf8'),
  }));
  const parsed = parseMigrationSources(migrationSources);
  for (const collection of [
    parsed.routines,
    parsed.triggers,
    parsed.policies,
    parsed.policyDrops,
    parsed.grants,
  ]) {
    for (const record of collection) record.version = migrationVersion(record.migration);
  }

  const knownRoutineNames = new Set([
    ...candidateNameSet(effectivePolicy),
    ...Object.keys(effectivePolicy.temporary_debt.routine_maximum_definitions).map((identity) =>
      identity.slice(identity.indexOf('.') + 1, identity.indexOf('(')),
    ),
  ]);
  const rustCalls = compiledRustSources(effectivePolicy).flatMap(
    ({ classification, path, source }) =>
      rustRoutineCallSites(source, path, classification, knownRoutineNames),
  );
  const allIdentities = [
    ...effectivePolicy.rls_helper_maximum.map((helper) => helper.identity),
    ...Object.keys(effectivePolicy.temporary_debt.routine_maximum_definitions),
  ];
  const candidateIdentities = new Set(
    effectivePolicy.rls_helper_maximum.map((helper) => helper.identity),
  );
  const catalogReferences = effectivePolicy.scope.catalog_reference_files.flatMap((path) =>
    catalogReferenceSites(
      readFileSync(join(root, path), 'utf8'),
      path,
      allIdentities,
      path.endsWith('.rs') ? 'rust' : 'ecmascript',
    ),
  );
  const observed = {
    catalog_references: catalogReferences,
    grants: parsed.grants,
    policies: parsed.policies,
    records: parsed.records,
    routines: parsed.routines,
    rust_calls: rustCalls,
    triggers: parsed.triggers,
  };
  validateAuthority(observed, effectivePolicy);
  return {
    version: 1,
    generated: true,
    authority: 'tooling/policies/postgres-boundary-policy.json',
    catalog_references: catalogReferences,
    final_rls_policies: finalPolicies(parsed.records).map(policyRecord),
    routine_definitions: parsed.routines.map((routine) => ({
      ...definitionRecord(routine),
      disposition: candidateIdentities.has(routineKey(routine))
        ? 'rls_only_candidate'
        : 'remove_in_m2r',
    })),
    routine_grants: parsed.grants.map(grantRecord),
    rls_policy_removals: parsed.policyDrops.map(policyDropRecord),
    rls_policy_references: parsed.policies.map(policyRecord),
    rust_call_sites: rustCalls.map((callSite) => rustCallRecord(callSite, effectivePolicy)),
    trigger_definitions: parsed.triggers.map((trigger) => ({
      ...triggerRecord(trigger),
      disposition: 'remove_in_m2r',
    })),
  };
}

export function checkRepository() {
  const policy = JSON.parse(readFileSync(policyPath, 'utf8'));
  const expected = JSON.parse(readFileSync(observationsPath, 'utf8'));
  const actual = observeRepository(policy);
  assert(
    expected.generated === true &&
      expected.authority === 'tooling/policies/postgres-boundary-policy.json',
    'PostgreSQL observations must be generated evidence, not an authority file',
  );
  for (const field of [
    'catalog_references',
    'final_rls_policies',
    'routine_definitions',
    'routine_grants',
    'rls_policy_references',
    'rls_policy_removals',
    'rust_call_sites',
    'trigger_definitions',
  ]) {
    compareRecords(actual[field], expected[field], `generated PostgreSQL ${field}`);
  }
}

const invokedDirectly = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (invokedDirectly) {
  const observed = observeRepository();
  if (process.argv.includes('--write-observations')) {
    writeFileSync(observationsPath, `${JSON.stringify(observed, null, 2)}\n`);
    console.log(`Wrote ${relative(root, observationsPath)} from the fixed ADR-0016 policy.`);
  } else if (process.argv.includes('--observe')) {
    console.log(JSON.stringify(observed, null, 2));
  } else {
    checkRepository();
    console.log(
      'PostgreSQL boundary matches the fixed ADR-0016 policy and generated observations.',
    );
  }
}
