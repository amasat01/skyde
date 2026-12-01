// Conditions: the small expression language of a manifest's `when`, `enable` and toggle `value`.
// Identifiers are context keys (`view`, `selection.kind`, `echo.snap`), strings are single-quoted,
// operators are `==`, `!=`, `!`, `&&`, `||` and parentheses; a bare key is its truthiness. The
// source is parsed by recursive descent into closures and never evaluated as script. Pure: used by
// plugins.js and ribbon.js to decide what is shown and enabled.

/** A malformed condition; the message quotes the source and says where it went wrong. */
export class WhenError extends Error {}

const TOKEN = /\s*(?:([a-z][A-Za-z0-9.]*)|'([^']*)'|(==|!=|&&|\|\||[!()]))/y;

/** Split `source` into {key} / {text} / {op} tokens; a character that is none of them throws. */
function tokenize(source) {
  const tokens = [];
  TOKEN.lastIndex = 0;
  while (TOKEN.lastIndex < source.length && source.slice(TOKEN.lastIndex).trim()) {
    const at = TOKEN.lastIndex,
      m = TOKEN.exec(source);
    if (!m) {
      const bad = source.slice(at).trimStart()[0];
      throw new WhenError(`condition "${source}": unexpected "${bad}"`);
    }
    tokens.push(m[1] ? { key: m[1] } : m[2] !== undefined ? { text: m[2] } : { op: m[3] });
  }
  return tokens;
}

/** The context keys condition `source` reads, in the order they appear; a malformed one throws. */
export function keysOf(source) {
  compile(source);
  return new Set(tokenize(source).flatMap((t) => (t.key ? [t.key] : [])));
}

/**
 * Compile `source` into `(get) => boolean`, where `get(key)` gives the value of a context key.
 * Throws WhenError when the source is empty or malformed.
 */
export function compile(source) {
  const fail = (why) => new WhenError(`condition "${source}": ${why}`);
  const tokens = tokenize(source);
  let at = 0;
  const peek = () => tokens[at],
    isOp = (op) => peek()?.op === op;

  // value := key | 'string' | ( or )
  function primary() {
    const t = tokens[at++];
    if (!t) throw fail("it ends where a key, a string or ( was expected");
    if (t.key) return (get) => get(t.key);
    if (t.text !== undefined) return () => t.text;
    if (t.op === "(") {
      const inner = or();
      if (!isOp(")")) throw fail("a ( is never closed");
      at++;
      return inner;
    }
    throw fail(`"${t.op}" where a key, a string or ( was expected`);
  }
  // compare := value [(== | !=) value]
  function compare() {
    const left = primary();
    if (isOp("==") || isOp("!=")) {
      const equal = tokens[at++].op === "==",
        right = primary();
      return (get) => (left(get) === right(get)) === equal;
    }
    return left;
  }
  // not := ! not | compare
  function not() {
    if (!isOp("!")) return compare();
    at++;
    const inner = not();
    return (get) => !inner(get);
  }
  function and() {
    const parts = [not()];
    while (isOp("&&")) (at++, parts.push(not()));
    return (get) => parts.every((p) => p(get));
  }
  function or() {
    const parts = [and()];
    while (isOp("||")) (at++, parts.push(and()));
    return (get) => parts.some((p) => p(get));
  }

  if (!tokens.length) throw fail("it is empty");
  const whole = or();
  if (at < tokens.length) throw fail(`unexpected "${tokens[at].op ?? tokens[at].key ?? "text"}"`);
  return (get) => !!whole(get);
}
