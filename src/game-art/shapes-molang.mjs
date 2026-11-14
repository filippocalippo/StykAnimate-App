/** The part of the game's expression language (Molang) that its entity files use to choose a mob's shape,
 * pictures and visible parts, and to set its standing pose: numbers, strings, `query.*`, `variable.*`, `temp.*`,
 * `context.*`, `math.*`, `this`, `Texture.*`, `Geometry.*`, `Material.*`, `Array.*[…]`, the usual operators,
 * `?:`, `??`, assignments and `return`. Names are not case-sensitive.
 *
 * Nothing here runs the game: every query the caller does not answer is 0, every function 0, so an expression
 * gives the value the game shows for a plain grown mob standing still. Sources are bounded (length, depth), and
 * parsed forms are kept in a small bounded cache. */

const MAX_SOURCE = 4096, MAX_DEPTH = 64, CACHE_SIZE = 512;
const RADIANS = Math.PI / 180;
const cache = new Map();

export class MolangError extends Error {}

/** A reference to one of an entity's named resources: `{kind: 'texture' | 'geometry' | 'material', name}`. */
const reference = (kind, name) => ({kind, name});
export const isReference = value => value !== null && typeof value === 'object' && typeof value.kind === 'string';

/** The value of `source` in `scope`: `{query(name, args), variables: Map, arrays: {name: [source]}, this}`. A
 * number, a string or a resource reference. Throws MolangError for what it cannot read. */
export function evaluate(source, scope = {}) {
  if (typeof source === 'number') return source;
  if (typeof source === 'boolean') return source ? 1 : 0;
  if (typeof source !== 'string') throw new MolangError('Not an expression');
  return run(parse(source), {variables: scope.variables ?? new Map(), temps: new Map(), scope, depth: 0}) ?? 0;
}
export const truthy = value => value != null && (isReference(value) || (typeof value === 'string' ? value.length > 0 : value !== 0 && !Number.isNaN(value)));

/** The names an expression reads, as `query.name` / `variable.name` strings, with the arrays it indexes by each. */
export function namesIn(source) {
  const out = {reads: new Set(), indexes: new Map(), compares: []};
  if (typeof source !== 'string') return out;
  const walk = node => {
    if (!node || typeof node !== 'object') return;
    if (node.type === 'name' && /^(?:query|variable)\./.test(node.name)) out.reads.add(node.name);
    if (node.type === 'binary' && (node.op === '==' || node.op === '!=')) {
      for (const [a, b] of [[node.left, node.right], [node.right, node.left]]) if (a.type === 'name' && /^(?:query|variable)\./.test(a.name) && b.type === 'number') out.compares.push([a.name, b.value]);
    }
    if (node.type === 'index' && node.target.type === 'name' && node.target.name.startsWith('array.') && node.index.type === 'name') {
      const array = node.target.name.slice(6);
      if (!out.indexes.has(node.index.name)) out.indexes.set(node.index.name, new Set());
      out.indexes.get(node.index.name).add(array);
    }
    for (const value of Object.values(node)) if (Array.isArray(value)) value.forEach(walk); else if (value && typeof value === 'object') walk(value);
  };
  walk(parse(source));
  return out;
}

// ---- parser

const ALIASES = {q: 'query', v: 'variable', t: 'temp', c: 'context'};
function parse(source) {
  if (cache.has(source)) return cache.get(source);
  if (source.length > MAX_SOURCE) throw new MolangError('Expression too long');
  const tokens = tokenize(source);
  let at = 0, depth = 0;
  const peek = () => tokens[at], next = () => tokens[at++];
  const accept = text => peek()?.text === text ? next() : null;
  const expect = text => { if (!accept(text)) throw new MolangError(`Expected ${text}`); };
  const nested = fn => { if (++depth > MAX_DEPTH) throw new MolangError('Too deep'); try { return fn(); } finally { depth--; } };

  const statements = () => {
    const list = [];
    while (peek()) {
      if (accept(';')) continue;
      if (peek().text === 'return') { next(); list.push({type: 'return', value: expression()}); }
      else {
        const target = expression();
        if (accept('=')) list.push({type: 'assign', target, value: expression()}); else list.push({type: 'expression', value: target});
      }
      if (peek() && !accept(';')) throw new MolangError(`Unexpected ${peek().text}`);
    }
    return list;
  };
  const expression = () => nested(conditional);
  function conditional() {
    const test = coalesce();
    if (!accept('?')) return test;
    const yes = expression();
    return {type: 'conditional', test, yes, no: accept(':') ? expression() : {type: 'number', value: 0}};
  }
  const binary = (operators, inner) => () => {
    let left = inner();
    for (let op; (op = operators.find(text => peek()?.text === text));) { next(); left = {type: 'binary', op, left, right: inner()}; }
    return left;
  };
  const multiplicative = binary(['*', '/'], unary);
  const additive = binary(['+', '-'], multiplicative);
  const relational = binary(['<=', '>=', '<', '>'], additive);
  const equality = binary(['==', '!='], relational);
  const and = binary(['&&'], equality);
  const or = binary(['||'], and);
  const coalesce = binary(['??'], or);
  function unary() {
    if (accept('!')) return {type: 'not', value: nested(unary)};
    if (accept('-')) return {type: 'negate', value: nested(unary)};
    return postfix(primary());
  }
  function postfix(node) {
    for (;;) {
      if (accept('[')) { const index = expression(); expect(']'); node = {type: 'index', target: node, index}; }
      else if (node.type === 'name' && accept('(')) {
        const args = [];
        if (!accept(')')) { do args.push(expression()); while (accept(',')); expect(')'); }
        node = {type: 'call', name: node.name, args};
      } else return node;
    }
  }
  function primary() {
    const token = next();
    if (!token) throw new MolangError('Unexpected end');
    if (token.type === 'number') return {type: 'number', value: token.value};
    if (token.type === 'string') return {type: 'string', value: token.value};
    if (token.text === '(') { const inner = expression(); expect(')'); return inner; }
    if (token.text === '{') { // a block of statements: its value is what it returns
      const body = [];
      while (peek() && peek().text !== '}') { if (accept(';')) continue; const target = expression(); body.push(accept('=') ? {type: 'assign', target, value: expression()} : {type: 'expression', value: target}); }
      expect('}');
      return {type: 'block', body};
    }
    if (token.type === 'name') {
      const name = token.text.toLowerCase();
      if (name === 'true') return {type: 'number', value: 1};
      if (name === 'false') return {type: 'number', value: 0};
      if (name === 'this') return {type: 'this'};
      const [head, ...rest] = name.split('.');
      return {type: 'name', name: [ALIASES[head] ?? head, ...rest].join('.')};
    }
    throw new MolangError(`Unexpected ${token.text}`);
  }
  const tree = statements();
  if (cache.size >= CACHE_SIZE) cache.delete(cache.keys().next().value);
  cache.set(source, tree);
  return tree;
}

function tokenize(source) {
  const tokens = [], pattern = /\s*(?:(\d+(?:\.\d*)?(?:e[+-]?\d+)?f?|\.\d+f?)|('[^']*')|([A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*)|(==|!=|<=|>=|&&|\|\||\?\?|->|[-+*/!<>?:;,()[\]{}=]))/y;
  let at = 0;
  while (at < source.length) {
    if (/^\s*$/.test(source.slice(at))) break;
    pattern.lastIndex = at;
    const match = pattern.exec(source);
    if (!match) throw new MolangError(`Cannot read "${source.slice(at, at + 12)}"`);
    at = pattern.lastIndex;
    if (match[1] !== undefined) tokens.push({type: 'number', value: Number.parseFloat(match[1].replace(/f$/, '')), text: match[1]});
    else if (match[2] !== undefined) tokens.push({type: 'string', value: match[2].slice(1, -1), text: match[2]});
    else if (match[3] !== undefined) tokens.push({type: 'name', text: match[3]});
    else tokens.push({type: 'op', text: match[4]});
  }
  return tokens;
}

// ---- evaluation

class Return { constructor(value) { this.value = value; } }
function run(statements, state) {
  let last = 0;
  try {
    for (const statement of statements) last = step(statement, state);
  } catch (signal) { if (signal instanceof Return) return signal.value; throw signal; }
  return last;
}
function step(statement, state) {
  if (statement.type === 'return') throw new Return(value(statement.value, state));
  if (statement.type === 'assign') {
    const target = statement.target;
    if (target.type !== 'name') throw new MolangError('Cannot assign');
    const [head, ...rest] = target.name.split('.'), key = rest.join('.');
    const result = value(statement.value, state);
    if (head === 'variable') state.variables.set(key, result); else if (head === 'temp') state.temps.set(key, result);
    return result;
  }
  return value(statement.value, state);
}
const number = v => typeof v === 'number' ? v : isReference(v) ? 1 : typeof v === 'string' ? (v ? 1 : 0) : 0;
function value(node, state) {
  if (++state.depth > 10000) throw new MolangError('Too much work');
  switch (node.type) {
    case 'number': case 'string': return node.value;
    case 'this': return state.scope.this ?? 0;
    case 'not': return truthy(value(node.value, state)) ? 0 : 1;
    case 'negate': return -number(value(node.value, state));
    case 'conditional': return truthy(value(node.test, state)) ? value(node.yes, state) : value(node.no, state);
    case 'block': { let last = 0; for (const statement of node.body) last = step(statement, state); return last; }
    case 'binary': {
      if (node.op === '&&') return truthy(value(node.left, state)) && truthy(value(node.right, state)) ? 1 : 0;
      if (node.op === '||') return truthy(value(node.left, state)) || truthy(value(node.right, state)) ? 1 : 0;
      const left = value(node.left, state), right = value(node.right, state);
      switch (node.op) {
        case '??': return left ?? right;
        case '==': return same(left, right) ? 1 : 0;
        case '!=': return same(left, right) ? 0 : 1;
        case '<': return number(left) < number(right) ? 1 : 0;
        case '>': return number(left) > number(right) ? 1 : 0;
        case '<=': return number(left) <= number(right) ? 1 : 0;
        case '>=': return number(left) >= number(right) ? 1 : 0;
        case '+': return number(left) + number(right);
        case '-': return number(left) - number(right);
        case '*': return number(left) * number(right);
        case '/': return number(right) === 0 ? 0 : number(left) / number(right);
      }
      throw new MolangError(`Operator ${node.op}`);
    }
    case 'name': return lookup(node.name, state);
    case 'index': {
      if (node.target.type !== 'name' || !node.target.name.startsWith('array.')) throw new MolangError('Only arrays are indexed');
      const list = state.scope.arrays?.[node.target.name.slice(6)];
      if (!Array.isArray(list) || !list.length) return 0;
      const at = Math.floor(number(value(node.index, state)));
      const element = list[((at % list.length) + list.length) % list.length];
      return typeof element === 'string' ? run(parse(element), state) : element;
    }
    case 'call': return call(node, state);
  }
  throw new MolangError(`Cannot evaluate ${node.type}`);
}
const same = (a, b) => (a ??= 0, b ??= 0, isReference(a) || isReference(b) ? isReference(a) && isReference(b) && a.kind === b.kind && a.name === b.name : a === b);
function lookup(name, state) {
  const [head, ...rest] = name.split('.'), key = rest.join('.');
  switch (head) {
    case 'query': return state.scope.query?.(key, []) ?? 0;
    case 'variable': return state.variables.get(key); // undefined until set: `??` falls through it
    case 'temp': return state.temps.get(key);
    case 'context': return 0;
    case 'texture': case 'geometry': case 'material': return reference(head, key);
    case 'math': if (key === 'pi') return Math.PI; return 0;
  }
  return 0;
}
const MATH = {
  abs: Math.abs, floor: Math.floor, ceil: Math.ceil, round: Math.round, trunc: Math.trunc, sqrt: x => Math.sqrt(Math.max(0, x)),
  sin: x => Math.sin(x * RADIANS), cos: x => Math.cos(x * RADIANS), asin: x => Math.asin(Math.max(-1, Math.min(1, x))) / RADIANS,
  acos: x => Math.acos(Math.max(-1, Math.min(1, x))) / RADIANS, atan: x => Math.atan(x) / RADIANS, atan2: (y, x) => Math.atan2(y, x) / RADIANS,
  exp: Math.exp, ln: x => x > 0 ? Math.log(x) : 0, pow: Math.pow, min: Math.min, max: Math.max, mod: (a, b) => b ? a % b : 0,
  clamp: (x, lo, hi) => Math.max(lo, Math.min(hi, x)), lerp: (a, b, t) => a + (b - a) * t, lerprotate: (a, b, t) => a + (b - a) * t,
  sign: Math.sign, hermite_blend: t => 3 * t * t - 2 * t * t * t, min_angle: x => ((x + 180) % 360 + 360) % 360 - 180,
};
function call(node, state) {
  const [head, ...rest] = node.name.split('.'), key = rest.join('.');
  const args = node.args.map(arg => value(arg, state));
  if (head === 'math') {
    const fn = MATH[key];
    if (!fn) return 0; // random and dice give their lowest outcome: 0
    const result = fn(...args.map(number));
    return Number.isFinite(result) ? result : 0;
  }
  if (head === 'query') return state.scope.query?.(key, args) ?? 0;
  return 0;
}
