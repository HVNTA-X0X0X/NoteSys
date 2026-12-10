//! A bounded, data-only JavaScript host for vault queries and text-based layout plugins.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use rquickjs::{Context, Function, Promise, Runtime};
use serde::Deserialize;
use serde_json::{Value, json};

use super::vault::VaultIndex;

#[derive(Clone, Deserialize, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    Text { text: String },
    Heading { text: String },
    Action { label: String, action: String },
    Draft { text: String },
    List { items: Vec<String> },
    Table { columns: Vec<String>, rows: Vec<Vec<String>> },
}

const PRELUDE: &str = r#"
'use strict';
const {rows, current} = JSON.parse(__notesys_inputs);
const out = [];
const views = new Map();
const asText = (v) => {
  if (v === undefined || v === null) return '';
  if (Array.isArray(v)) return v.map(asText).join(', ');
  if (typeof v === 'object' && typeof v.path === 'string') return v.display || v.path;
  return String(v);
};
const text = (v) => asText(v).slice(0, 2000);
const AP = Object.freeze({
  filter: Array.prototype.filter,
  map: Array.prototype.map,
  flatMap: Array.prototype.flatMap,
  flat: Array.prototype.flat,
  slice: Array.prototype.slice,
  join: Array.prototype.join,
  reverse: Array.prototype.reverse,
  sort: Array.prototype.sort,
  includes: Array.prototype.includes,
  some: Array.prototype.some,
  every: Array.prototype.every,
  find: Array.prototype.find,
  findIndex: Array.prototype.findIndex,
  forEach: Array.prototype.forEach,
  reduce: Array.prototype.reduce,
});
function toPlainArray(values) {
  if (values == null) return [];
  if (typeof values === 'string') return [values];
  if (Array.isArray(values)) return AP.slice.call(values, 0);
  if (typeof values[Symbol.iterator] === 'function') return Array.from(values);
  return [values];
}
function dataArray(values) {
  const array = toPlainArray(values);
  const wrap = (fn) => (...args) => dataArray(fn.apply(array, args));
  const sumRaw = () => AP.reduce.call(array, (sum, value) => sum + Number(value || 0), 0);
  Object.defineProperties(array, {
    where: { value: wrap(AP.filter) },
    filter: { value: wrap(AP.filter) },
    map: { value: wrap(AP.map) },
    flatMap: { value: wrap(AP.flatMap) },
    slice: { value: wrap(AP.slice) },
    concat: { value: (...others) => {
      const merged = AP.slice.call(array, 0);
      for (const other of others) {
        if (other != null && (Array.isArray(other) || typeof other[Symbol.iterator] === 'function') && typeof other !== 'string') {
          for (const item of other) merged.push(item);
        } else {
          merged.push(other);
        }
      }
      return dataArray(merged);
    } },
    lconcat: { value: (other) => dataArray([...AP.slice.call(array, 0), ...toPlainArray(other)]) },
    join: { value: (separator = ', ') => AP.join.call(array, separator) },
    to: { value: key => dataArray(AP.flatMap.call(array, item => item?.[key] ?? [])) },
    expand: { value: key => dataArray(AP.flatMap.call(array, item => item?.[key] ?? [])) },
    flat: { value: (depth = 1) => dataArray(AP.flat.call(array, depth)) },
    reverse: { value: () => dataArray(AP.reverse.call(AP.slice.call(array, 0))) },
    nonNull: { value: () => dataArray(AP.filter.call(array, x => x !== null && x !== undefined)) },
    includes: { value: (v, from) => AP.includes.call(array, v, from) },
    some: { value: (fn) => AP.some.call(array, fn) },
    every: { value: (fn) => AP.every.call(array, fn) },
    find: { value: (fn) => AP.find.call(array, fn) },
    findIndex: { value: (fn) => AP.findIndex.call(array, fn) },
    forEach: { value: (fn) => AP.forEach.call(array, fn) },
    reduce: { value: function(fn, init) {
      return arguments.length >= 2 ? AP.reduce.call(array, fn, init) : AP.reduce.call(array, fn);
    } },
    sum: { value: sumRaw },
    avg: { value: () => (array.length ? sumRaw() / array.length : undefined) },
    min: { value: () => (array.length ? AP.reduce.call(array, (a, b) => (a < b ? a : b), array[0]) : undefined) },
    max: { value: () => (array.length ? AP.reduce.call(array, (a, b) => (a > b ? a : b), array[0]) : undefined) },
    product: { value: () => AP.reduce.call(array, (p, v) => p * Number(v), 1) },
    count: { value: () => array.length },
    limit: { value: (n) => dataArray(AP.slice.call(array, 0, Math.max(0, Number(n) || 0))) },
    sort: { value: (key = x => x, direction = 'asc') => {
      const copy = AP.slice.call(array, 0);
      const s = direction === 'desc' ? -1 : 1;
      AP.sort.call(copy, (a, b) => {
        const l = key(a), r = key(b);
        return (l === r ? 0 : l == null ? 1 : r == null ? -1 : l < r ? -1 : 1) * s;
      });
      return dataArray(copy);
    } },
    distinct: { value: (key = x => x) => {
      const seen = new Set();
      return dataArray(AP.filter.call(array, x => {
        const k = key(x);
        if (seen.has(k)) return false;
        seen.add(k);
        return true;
      }));
    } },
    array: { value: () => AP.slice.call(array, 0) },
    first: { value: () => array[0] },
    last: { value: () => array[array.length - 1] },
    groupBy: { value: (fn) => {
      const groups = new Map();
      AP.forEach.call(array, (value) => {
        const key = fn(value);
        const items = groups.get(key) || [];
        items.push(value);
        groups.set(key, items);
      });
      return dataArray(Array.from(groups, ([key, items]) => ({ key, rows: dataArray(items) })));
    } },
  });
  return new Proxy(array, { get(target, key, receiver) {
    if (typeof key !== 'string' || Reflect.has(target, key) || /^\d+$/.test(key) || key === 'then' || key === 'toJSON') {
      return Reflect.get(target, key, receiver);
    }
    return target.to(key);
  } });
}
const linkMatch = (link, target) => {
  const clean = String(target).replace(/\.md$/i, '').toLowerCase();
  const path = String(link?.path ?? link ?? '').replace(/\.md$/i, '').toLowerCase();
  return path === clean || path.endsWith('/' + clean);
};
const selected = (source = '') => {
  source = String(source).trim();
  if (!source) return rows;
  const tokens = source.match(/outgoing\(\[\[[^\]]+\]\]\)|\[\[[^\]]+\]\]|"(?:\\.|[^"\\])*"|#[^\s()]+|[()]|[-!]|[^\s()]+/gi) || [];
  let cursor = 0;
  function atom(depth) {
    if (depth > 64) throw new Error('Source expression is too deeply nested');
    const token = tokens[cursor++];
    if (!token) throw new Error('Expected a source expression');
    const lower = token.toLowerCase();
    if (token === '-' || token === '!' || lower === 'not') {
      const child = atom(depth+1); return page => !child(page);
    }
    if (token === '(') {
      const child = disjunction(depth+1);
      if (tokens[cursor++] !== ')') throw new Error('Expected closing parenthesis');
      return child;
    }
    if (token.startsWith('#')) return page => (page.file?.tags || []).some(tag => tag === token || tag.startsWith(token+'/'));
    if (token.startsWith('"')) {
      const folder = JSON.parse(token).replace(/\/$/, '');
      return page => !folder || page.file.folder === folder || page.file.folder.startsWith(folder+'/');
    }
    if (lower.startsWith('outgoing([[') && token.endsWith(']])')) {
      const target = token.slice(11, -3).trim();
      const sourcePage = rows.find(p => linkMatch(p.file?.path, target) || linkMatch(p.file?.name, target));
      const targets = sourcePage?.file?.outlinks || [];
      return page => targets.some(link => linkMatch(page.file?.path, link.path) || linkMatch(page.file?.name, link.path));
    }
    if (token.startsWith('[[') && token.endsWith(']]')) {
      const target = token.slice(2, -2).trim();
      return page => (page.file?.outlinks || []).some(link => linkMatch(link, target));
    }
    throw new Error('Expected a tag, quoted folder, [[link]], or parenthesized source');
  }
  function conjunction(depth) {
    const terms = [atom(depth)];
    while (tokens[cursor] && (tokens[cursor].toLowerCase() === 'and' || tokens[cursor] === '&')) { cursor++; terms.push(atom(depth)); }
    return page => terms.every(term => term(page));
  }
  function disjunction(depth) {
    const terms = [conjunction(depth)];
    while (tokens[cursor] && (tokens[cursor].toLowerCase() === 'or' || tokens[cursor] === '|')) { cursor++; terms.push(conjunction(depth)); }
    return page => terms.some(term => term(page));
  }
  const match = disjunction(0);
  if (cursor !== tokens.length) throw new Error('Unexpected source token: '+tokens[cursor]);
  return rows.filter(match);
};
const mkDate = (input) => {
  const d = input instanceof Date ? new Date(input.getTime())
    : (input === 'now' || input === 'today') ? new Date()
    : new Date(String(input));
  if (Number.isNaN(d.getTime())) return null;
  if (input === 'today') d.setHours(0, 0, 0, 0);
  return Object.freeze({
    year: d.getFullYear(), month: d.getMonth() + 1, day: d.getDate(),
    hour: d.getHours(), minute: d.getMinutes(), second: d.getSeconds(),
    ts: d.getTime(),
    toMillis: () => d.getTime(),
    toISO: () => d.toISOString(),
    toISODate: () => d.toISOString().slice(0, 10),
    toString: () => d.toISOString().slice(0, 10),
    plus: (dur) => mkDate(new Date(d.getTime() + (dur?.toMillis ? dur.toMillis() : Number(dur) || 0))),
    minus: (dur) => mkDate(new Date(d.getTime() - (dur?.toMillis ? dur.toMillis() : Number(dur) || 0))),
    diff: (other, unit = 'days') => {
      const ms = d.getTime() - (other?.toMillis ? other.toMillis() : new Date(other).getTime());
      const scale = { milliseconds: 1, seconds: 1000, minutes: 60000, hours: 3600000, days: 86400000, weeks: 604800000 };
      return ms / (scale[unit] || 86400000);
    },
  });
};
const mkDuration = (spec) => {
  let ms = 0;
  const units = {
    ms: 1, millisecond: 1, milliseconds: 1,
    s: 1000, sec: 1000, second: 1000, seconds: 1000,
    m: 60000, min: 60000, minute: 60000, minutes: 60000,
    h: 3600000, hr: 3600000, hour: 3600000, hours: 3600000,
    d: 86400000, day: 86400000, days: 86400000,
    w: 604800000, week: 604800000, weeks: 604800000,
  };
  if (typeof spec === 'string') {
    for (const [, n, u] of spec.matchAll(/(-?\d+(?:\.\d+)?)\s*([a-z]+)/gi)) {
      ms += Number(n) * (units[u.toLowerCase()] || 0);
    }
  } else if (spec && typeof spec === 'object') {
    for (const [k, v] of Object.entries(spec)) ms += Number(v) * (units[k.toLowerCase()] || 0);
  }
  return Object.freeze({
    as: (u = 'milliseconds') => ms / (units[u.toLowerCase()] || 1),
    toMillis: () => ms,
  });
};
const pathOf = v => typeof v === 'object' && v !== null ? v.path : v;
const normalized = (path, origin) => __vaultPath(pathOf(path), origin || current?.file?.path || '');
const io = Object.freeze({
  normalize: normalized,
  async load(path, origin) { return __vaultLoad(normalized(path, origin)) ?? undefined; },
  async csv(path, origin) {
    const result = __vaultCsv(normalized(path, origin));
    return result == null ? undefined : dataArray(JSON.parse(result));
  },
});
const dv = Object.freeze({
  pages: (source) => dataArray(selected(source)),
  pagePaths: (source) => dataArray(selected(source).map(p => p.file.path)),
  page: (value) => {
    const path = pathOf(value);
    const relative = normalized(path);
    return rows.find(p => p.file.path === relative || p.file.path === relative + '.md')
      || rows.find(p => p.file.path === path || p.file.name === path || p.file.path === path + '.md');
  },
  current: () => current,
  array: dataArray,
  isArray: Array.isArray,
  io,
  date: mkDate,
  duration: mkDuration,
  compare: (a, b) => (a === b ? 0 : a == null ? 1 : b == null ? -1 : a < b ? -1 : 1),
  equal: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  clone: (v) => JSON.parse(JSON.stringify(v)),
  sectionLink: (path, section, embed, display) => ({path, section, embed, display: display || section}),
  blockLink: (path, block, embed, display) => ({path, block, embed, display: display || block}),
  taskList: (tasks, groupByFile = true) => {
    const groups = new Map();
    for (const task of Array.from(tasks).slice(0, 250)) {
      const path = groupByFile ? task.path : '';
      const items = groups.get(path) || [];
      items.push((task.completed ? '[x] ' : '[ ] ') + text(task.text));
      groups.set(path, items);
    }
    for (const [path, items] of groups) {
      if (path) emit({kind:'heading', text:text(path)});
      emit({kind:'list', items});
    }
  },
  fileLink: (path, embed, display) => ({path, display, embed}),
  paragraph: (value) => emit({kind:'text', text:text(value)}),
  span: (value) => emit({kind:'text', text:text(value)}),
  el: (tag, value) => emit({kind:/^h[1-6]$/i.test(String(tag)) ? 'heading' : 'text', text:text(value)}),
  header: (_, value) => emit({kind:'heading', text:text(value)}),
  list: (items) => emit({kind:'list', items:Array.from(items).slice(0, 250).map(text)}),
  table: (columns, rows) => emit({kind:'table', columns:Array.from(columns).slice(0, 40).map(text),
    rows:Array.from(rows).slice(0, 250).map(row => Array.from(row).slice(0, 40).map(text))}),
  markdownList: (items) => Array.from(items).slice(0, 250).map(v => '- ' + text(v)).join('\n'),
  markdownTaskList: (tasks) => Array.from(tasks).slice(0, 250).map(t => `- [${t.completed ? 'x' : ' '}] ${text(t.text)}`).join('\n'),
  markdownTable: (columns, rows) => {
    const cols = Array.from(columns).slice(0, 40).map(text);
    const lines = [cols, cols.map(() => '---'), ...Array.from(rows).slice(0, 250).map(r => Array.from(r).slice(0, 40).map(text))];
    return lines.map(r => '| ' + r.join(' | ') + ' |').join('\n');
  },
  func: Object.freeze({
    contains: (a, b) => Array.isArray(a) ? a.includes(b) : String(a ?? '').includes(String(b ?? '')),
    icontains: (a, b) => String(a ?? '').toLowerCase().includes(String(b ?? '').toLowerCase()),
    lower: (s) => String(s ?? '').toLowerCase(),
    upper: (s) => String(s ?? '').toUpperCase(),
    replace: (s, a, b) => String(s ?? '').split(String(a)).join(String(b)),
    default: (v, fallback) => (v === null || v === undefined || v === '') ? fallback : v,
    choice: (cond, a, b) => cond ? a : b,
    length: (v) => (v == null ? 0 : Array.isArray(v) || typeof v === 'string' ? v.length : Object.keys(v).length),
    round: (n, d = 0) => Number(Number(n).toFixed(d)),
    sum: (arr) => Array.from(arr).reduce((a, b) => a + Number(b || 0), 0),
    average: (arr) => { const a = Array.from(arr); return a.length ? a.reduce((x, y) => x + Number(y || 0), 0) / a.length : null; },
  }),
});
function emit(block) { if (out.length >= 60) throw new Error('Too many results'); out.push(block); }
const dataview = dv;
"#;

pub fn pages(index: &VaultIndex, current: &Path) -> (Vec<Value>, Value) {
    let mut inlinks: HashMap<String, Vec<Value>> = HashMap::new();
    for note in index.markdown_notes.values().take(6000) {
        let entry = json!({ "path": note.rel_path, "display": note.title });
        for link in &note.links {
            inlinks.entry(link.target.to_lowercase()).or_default().push(entry.clone());
        }
    }
    let page = |note: &super::vault::VaultFileEntry| {
        let frontmatter = serde_json::to_value(&note.typed_properties).unwrap_or_else(|_| json!({}));
        let mut fields = frontmatter.clone();
        let tags: Vec<String> = note.tags.iter().map(|tag| format!("#{tag}")).collect();
        let incoming = inlinks
            .get(&note.rel_path.to_lowercase())
            .or_else(|| inlinks.get(&note.stem.to_lowercase()))
            .cloned()
            .unwrap_or_default();
        fields["file"] = json!({
            "path": note.rel_path, "name": note.stem,
            "ext": note.rel_path.rsplit_once('.').map_or("md", |(_, ext)| ext),
            "link": { "path": note.rel_path, "display": note.title },
            "folder": note.rel_path.rsplit_once('/').map_or("", |(folder, _)| folder),
            "tags": tags, "etags": tags,
            "aliases": note.aliases, "size": note.size_bytes(),
            "frontmatter": frontmatter,
            "outlinks": note.links.iter().map(|link| json!({"path": link.target, "display": link.display_text()})).collect::<Vec<_>>(),
            "inlinks": incoming,
            "tasks": note.tasks.iter().map(|(line, text, done, due)| json!({
                "path": note.rel_path, "line": line.saturating_sub(1), "text": text,
                "completed": done, "fullyCompleted": done, "checked": done,
                "status": if *done { "x" } else { " " }, "due": due
            })).collect::<Vec<_>>(),
        });
        fields
    };
    let current_page = index.markdown_notes.get(current).map(page).unwrap_or(Value::Null);
    let mut result = Vec::new();
    let mut bytes = 0;
    for note in index.markdown_notes.values().take(6000) {
        let value = page(note);
        bytes += value.to_string().len();
        if bytes > 2 * 1024 * 1024 { break; }
        result.push(value);
    }
    (result, current_page)
}

pub fn query(script: &str, rows: Vec<Value>, current: Value, root: Option<PathBuf>) -> Result<Vec<Output>, String> {
    evaluate(script, rows, current, "", root)
}

fn vault_path(path: &str, origin: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.contains(':') || path.contains('\0') { return None; }
    let folder = origin.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut parts = folder.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => { parts.pop()?; }
            part if part.starts_with('.') => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty() && parts.iter().all(|part| !part.starts_with('.'))).then(|| parts.join("/"))
}

fn load_vault_file(root: Option<&Path>, path: &str, remaining: &Cell<usize>, csv: bool) -> Option<String> {
    let root = root?;
    let path = vault_path(path, "")?;
    let relative = Path::new(&path);
    if !relative.components().all(|piece| matches!(piece, Component::Normal(_))) { return None; }
    let path = root.join(relative);
    let path = if path.extension().is_none() && !csv { path.with_extension("md") } else { path };
    if !path.extension()?.to_str()?.eq_ignore_ascii_case(if csv { "csv" } else { "md" }) { return None; }
    let path = super::mounted_vault::file_in_vault(root, &path).ok()?;
    if !path.strip_prefix(root).ok()?.components().all(|part| {
        matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.'))
    }) { return None; }
    use std::io::Read;
    let limit = remaining.get().min(256 * 1024);
    if limit == 0 { return None; }
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(limit as u64 + 1).read_to_string(&mut text).ok()?;
    remaining.set(remaining.get().saturating_sub(text.len()));
    if text.len() > limit { return None; }
    if !csv { return Some(text); }
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader.headers().ok()?.clone();
    let mut rows = Vec::new();
    for row in reader.records().take(1000) {
        let row = row.ok()?;
        rows.push(headers.iter().zip(row.iter()).map(|(key, value)| (key.to_owned(), value.to_owned())).collect::<std::collections::BTreeMap<_, _>>());
    }
    serde_json::to_string(&rows).ok()
}

const PLUGIN_HOST: &str = r#"
const commands = new Map();
const codeBlockProcessors = new Map();
const normalizePath = (p) => String(p ?? '').replace(/\\/g, '/').replace(/^\/+|\/+$/g, '').replace(/\/{2,}/g, '/');
function draftEditor(read, write) {
  let anchor = 0, head = 0;
  function lines() { return read().split(/\r?\n/); }
  function posToOffset(pos) {
    const value = read();
    let start = 0;
    for (let i = 0; i < pos.line; i++) {
      const end = value.indexOf('\n', start);
      if (end < 0) return value.length;
      start = end + 1;
    }
    const end = value.indexOf('\n', start);
    let limit = end < 0 ? value.length : end;
    if (end >= 0 && limit > start && value[limit-1] === '\r') limit--;
    return Math.min(limit, start + Math.max(0, pos.ch));
  }
  function offsetToPos(offset) {
    const parts = read().slice(0, Math.max(0,offset)).split('\n');
    return {line:parts.length-1, ch:parts[parts.length-1].replace(/\r$/, '').length};
  }
  function replace(value, start, end) {
    const before = read();
    write(before.slice(0,start) + value + before.slice(end));
    anchor = head = start + value.length;
  }
  return Object.freeze({
    getValue:read, setValue(value) { write(String(value)); anchor = head = 0; },
    lineCount:() => lines().length, lastLine:() => lines().length-1, getLine:n => lines()[n],
    posToOffset, offsetToPos,
    getCursor(which) { return offsetToPos(which === 'anchor' ? anchor : which === 'from' ? Math.min(anchor,head) : which === 'to' ? Math.max(anchor,head) : head); },
    setCursor(pos,ch) { anchor = head = posToOffset(typeof pos === 'number' ? {line:pos,ch:ch ?? 0} : pos); },
    setSelection(a,b=a) { anchor=posToOffset(a); head=posToOffset(b); },
    somethingSelected:() => anchor !== head,
    getSelection:() => read().slice(Math.min(anchor,head),Math.max(anchor,head)),
    replaceSelection(value) { replace(value,Math.min(anchor,head),Math.max(anchor,head)); },
    getRange(a,b) { return read().slice(posToOffset(a),posToOffset(b)); },
    replaceRange(value,a,b=a) { const x=posToOffset(a), y=posToOffset(b); replace(value,Math.min(x,y),Math.max(x,y)); },
  });
}
class TAbstractFile {
  constructor(path) {
    this.path = path;
    this.name = path.split('/').pop() || '';
  }
}
class TFolder extends TAbstractFile {
  constructor(path, children = []) { super(path); this.children = children; }
}
class TFile extends TAbstractFile {
  constructor(file) {
    super(file.path);
    const dot = this.name.lastIndexOf('.');
    this.extension = dot > 0 ? this.name.slice(dot + 1) : '';
    this.basename = dot > 0 ? this.name.slice(0, dot) : this.name;
    this.stat = { size: file.size || 0, ctime: 0, mtime: 0 };
  }
}
class Events {
  constructor() { this._handlers = new Map(); }
  on(name, cb) { const list = this._handlers.get(name) || []; list.push(cb); this._handlers.set(name, list); return { name, cb }; }
  off(name, cb) { const list = this._handlers.get(name) || []; this._handlers.set(name, list.filter(x => x !== cb)); }
  offref(ref) { if (ref) this.off(ref.name, ref.cb); }
  trigger(name, ...args) { for (const cb of (this._handlers.get(name) || [])) cb(...args); }
}
class Component {
  register() {}
  registerEvent() {}
  registerDomEvent() {}
  registerInterval(id) { return id; }
  addChild(child) { return child; }
}
class MarkdownView {
  constructor(file, editor) { this.file = file; this.editor = editor; }
  getViewType() { return 'markdown'; }
}
class ItemView extends Component {
  constructor(leaf) { super(); this.leaf = leaf; }
}
class Modal {
  constructor(app) {
    this.app = app;
    this.contentEl = {
      createEl: (tag, o) => dv.el(tag, o?.text ?? ''),
      createDiv: (o) => dv.paragraph(o?.text ?? ''),
      setText: (t) => dv.paragraph(t),
      empty() {},
    };
  }
  open() { if (this.onOpen) this.onOpen(); }
  close() { if (this.onClose) this.onClose(); }
}
class SuggestModal extends Modal {}
class FuzzySuggestModal extends SuggestModal {}
class PluginSettingTab {
  constructor(app, plugin) { this.app = app; this.plugin = plugin; }
  display() {}
  hide() {}
}
class Setting {
  constructor() {}
  setName() { return this; }
  setDesc() { return this; }
  setHeading() { return this; }
  addText(cb) { if (cb) cb({ setValue: () => ({ onChange: () => ({}) }), setPlaceholder: () => ({}) }); return this; }
  addToggle(cb) { if (cb) cb({ setValue: () => ({ onChange: () => ({}) }) }); return this; }
  addButton(cb) { if (cb) cb({ setButtonText: () => ({ onClick: () => ({}) }) }); return this; }
}
class Plugin extends Component {
  constructor() {
    super();
    this._data = null;
    const fileRows = rows.filter(row => row && row.file && typeof row.file.path === 'string');
    const files = new Map(fileRows.map(row => [row.file.path, new TFile(row.file)]));
    const active = files.get(current?.file?.path) ?? null;
    const caches = new Map(fileRows.map(row => [row.file.path, Object.freeze({
      frontmatter: row.file.frontmatter || {},
      tags: (row.file.tags || []).map(tag => ({ tag })),
      links: (row.file.outlinks || []).map(l => ({ link: l.path, displayText: l.display })),
    })]));
    this.app = Object.freeze({
      vault: Object.freeze({
        getMarkdownFiles: () => Array.from(files.values()),
        getFiles: () => Array.from(files.values()),
        getAllLoadedFiles: () => Array.from(files.values()),
        getFileByPath: path => files.get(normalizePath(path)) ?? null,
        getAbstractFileByPath: path => files.get(normalizePath(path)) ?? null,
        read: async (file) => __vaultLoad(normalized(file?.path ?? file)) ?? '',
        cachedRead: async (file) => __vaultLoad(normalized(file?.path ?? file)) ?? '',
        adapter: Object.freeze({
          read: async (path) => __vaultLoad(normalized(path)) ?? '',
          exists: async (path) => __vaultLoad(normalized(path)) !== null,
        }),
      }),
      metadataCache: Object.freeze({
        getFileCache: (file) => caches.get(file?.path) ?? null,
        getCache: (path) => caches.get(normalizePath(path)) ?? null,
        getFirstLinkpathDest: (linkpath) => {
          const target = normalizePath(linkpath);
          return files.get(target) || files.get(target + '.md')
            || Array.from(files.values()).find(f => f.basename === target) || null;
        },
      }),
      workspace: Object.freeze({
        getActiveFile: () => active,
        getActiveViewOfType: (ctor) => (ctor === MarkdownView && active ? new MarkdownView(active, null) : null),
        on: () => ({}),
        off: () => {},
      }),
    });
  }
  async loadData() { return this._data; }
  async saveData(data) { this._data = data; }
  addCommand(command) { commands.set(command.id, command); }
  registerBasesView(id, config) { views.set(id, config); }
  registerMarkdownCodeBlockProcessor(lang, handler) { codeBlockProcessors.set(lang, handler); }
  registerView() {}
  addStatusBarItem() { return { setText: (t) => dv.paragraph(t) }; }
  addRibbonIcon() { return {}; }
  addSettingTab() {}
}
class BasesView {
  constructor(controller) { this.controller = controller; this.data = controller.data; }
}
class Notice { constructor(message) { dv.paragraph(message); } }
const obsidian = Object.freeze({
  Plugin, BasesView, Notice, TFile, TFolder, TAbstractFile,
  Component, Events, MarkdownView, ItemView, Modal, SuggestModal,
  FuzzySuggestModal, Setting, PluginSettingTab, normalizePath,
});
const pathShim = Object.freeze({
  posix: null,
  join: (...parts) => normalizePath(parts.filter(Boolean).join('/')),
  basename: (p, ext = '') => {
    const base = normalizePath(p).split('/').pop() || '';
    return ext && base.endsWith(ext) ? base.slice(0, -ext.length) : base;
  },
  dirname: (p) => {
    const norm = normalizePath(p);
    const idx = norm.lastIndexOf('/');
    return idx < 0 ? '.' : norm.slice(0, idx);
  },
  extname: (p) => {
    const base = normalizePath(p).split('/').pop() || '';
    const idx = base.lastIndexOf('.');
    return idx > 0 ? base.slice(idx) : '';
  },
});
const require = (module) => {
  if (module === 'obsidian') return obsidian;
  if (module === 'path' || module === 'node:path') return pathShim;
  throw new Error('Unsupported plugin module: ' + module);
};
const module = {exports:{}};
const exports = module.exports;
"#;

pub fn plugin_layout(
    script: &str,
    kind: &str,
    rows: Vec<Value>,
    action: &str,
    root: Option<PathBuf>,
) -> Result<Vec<Output>, String> {
    let view = serde_json::to_string(kind).map_err(|error| error.to_string())?;
    let action = serde_json::to_string(action).map_err(|error| error.to_string())?;
    let script_lit = serde_json::to_string(script).map_err(|error| error.to_string())?;
    let code = format!(r#"
    const exported = (() => {{
      const runner = new Function('module', 'exports', 'require', {script_lit});
      runner(module, exports, require);
      return module.exports;
    }})();
    const PluginClass = exported.default || exported;
    const plugin = new PluginClass();
    if (plugin.onload) await plugin.onload();
    const layout = views.get({view});
    if (!layout) throw new Error('The plugin did not register the requested Bases layout.');
    const render = layout.render || (layout.factory && layout.factory({{ data: {{ data: rows }}, rows }}, {{
      createEl: (tag, options) => (tag.startsWith('h') ? dv.header(2, options?.text) : dv.paragraph(options?.text)),
      createDiv: (options) => dv.paragraph(options?.text),
    }}));
    const actions = Object.freeze({{
      action: {action},
      button: (label, action) => emit({{kind:'action', label:text(label), action:text(action)}}),
    }});
    if (typeof render === 'function') await render(rows, dv, actions);
    else if (render?.onDataUpdated) render.onDataUpdated();
    else if (!out.length) throw new Error('This layout requires unavailable Obsidian view APIs.');
    "#);
    evaluate(&code, rows, Value::Null, PLUGIN_HOST, root)
}

pub fn plugin_command(
    script: &str,
    command: &str,
    rows: Vec<Value>,
    current: Value,
    draft: Option<String>,
    root: Option<PathBuf>,
) -> Result<Vec<Output>, String> {
    let command = serde_json::to_string(command).map_err(|error| error.to_string())?;
    let draft = serde_json::to_string(&draft).map_err(|error| error.to_string())?;
    let script_lit = serde_json::to_string(script).map_err(|error| error.to_string())?;
    let code = format!(r#"
    const exported = (() => {{
      const runner = new Function('module', 'exports', 'require', {script_lit});
      runner(module, exports, require);
      return module.exports;
    }})();
    const PluginClass = exported.default || exported;
    const plugin = new PluginClass();
    if (plugin.onload) await plugin.onload();
    const id = {command};
    if (!id) {{
      if (commands.size) dv.table(['Command ID', 'Command'], Array.from(commands.values(), cmd => [cmd.id, cmd.name]));
      else dv.paragraph('The plugin registered no supported commands.');
    }} else {{
      const selected = commands.get(id);
      if (!selected) throw new Error('Unknown plugin command: ' + id);
      const initial = {draft};
      let buffer = initial;
      const editor = draftEditor(() => buffer, value => {{ buffer = value; }});
      if (selected.callback) await selected.callback();
      else if (initial != null && selected.editorCallback) await selected.editorCallback(editor, {{file:current?.file}});
      else if (initial != null && selected.editorCheckCallback) {{
        if (await selected.editorCheckCallback(true, editor, {{file:current?.file}})) {{
          await selected.editorCheckCallback(false, editor, {{file:current?.file}});
        }} else dv.paragraph('The editor command is unavailable for this note.');
      }}
      else if (selected.checkCallback) {{
        if (await selected.checkCallback(true)) await selected.checkCallback(false);
        else dv.paragraph('The command is unavailable in this vault.');
      }} else throw new Error('This command needs unavailable Obsidian editor APIs.');
      if (buffer !== initial) {{
        if (buffer.length > 256 * 1024) throw new Error('The edited draft exceeds 256 KB.');
        emit({{kind:'draft',text:buffer}});
      }}
      if (!out.length) dv.paragraph('Command finished.');
    }}
    "#);
    evaluate(&code, rows, current, PLUGIN_HOST, root)
}

fn evaluate(script: &str, rows: Vec<Value>, current: Value, host: &str, root: Option<PathBuf>) -> Result<Vec<Output>, String> {
    if script.len() > 256 * 1024 { return Err("JavaScript exceeds 256 KB.".into()); }
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(1024 * 1024);
    let deadline = Instant::now() + Duration::from_millis(160);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let context = Context::full(&runtime).map_err(|error| error.to_string())?;
    let serialized = json!({ "rows": rows, "current": current }).to_string();
    if serialized.len() > 3 * 1024 * 1024 { return Err("The vault query snapshot is too large.".into()); }
    context.with(|ctx| {
        ctx.globals().set("__notesys_inputs", serialized).map_err(|error| error.to_string())?;
        let budget = std::rc::Rc::new(Cell::new(512 * 1024));
        ctx.globals().set("__vaultPath", Function::new(ctx.clone(), |path: String, origin: String| vault_path(&path, &origin))
            .map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        let root_csv = root.clone();
        let csv_budget = budget.clone();
        ctx.globals().set("__vaultLoad", Function::new(ctx.clone(), move |path: Option<String>| {
            load_vault_file(root.as_deref(), &path?, &budget, false)
        }).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        ctx.globals().set("__vaultCsv", Function::new(ctx.clone(), move |path: Option<String>| {
            load_vault_file(root_csv.as_deref(), &path?, &csv_budget, true)
        }).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        let code = format!("{PRELUDE}\n{host}\n(async () => {{ await (async () => {{\n{script}\n}})(); return JSON.stringify(out); }})()");
        let output = ctx.eval::<Promise, _>(code).and_then(|promise| promise.finish::<String>()).map_err(|error| {
            if error.is_exception() {
                if let Ok(message) = ctx.catch().as_object().ok_or(()).and_then(|o| o.get::<_, String>("message").map_err(|_| ())) {
                    return message;
                }
            }
            error.to_string()
        })?;
        if output.len() > 4 * 1024 * 1024 { return Err("JavaScript output exceeds the display limit.".into()); }
        serde_json::from_str(&output).map_err(|error| error.to_string())
    })
}

#[test]
fn uses_real_javascript_and_limits_execution() {
    let rows = vec![json!({"title":"Optics","mark":5,"file":{"path":"Optics.md","tags":["#science"]}})];
    let answer = query(r##"dv.table(["Title"], dv.pages("#science").where(p => p.mark > 4).map(p => [p.title]));"##, rows, Value::Null, None).unwrap();
    assert_eq!(answer, [Output::Table { columns: vec!["Title".into()], rows: vec![vec!["Optics".into()]] }]);
    assert!(query("while (true) {}", vec![], Value::Null, None).is_err());
    assert!(query("require('fs')", vec![], Value::Null, None).is_err());
    let output = plugin_layout(r#"module.exports = class extends require('obsidian').Plugin {
      onload() { this.registerBasesView('agenda', { render(rows, dv) { dv.list(rows.map(row => row.title)); } }); }
    }"#, "agenda", vec![json!({"title":"Math"})], "", None).unwrap();
    assert_eq!(output, [Output::List { items: vec!["Math".into()] }]);
}

#[test]
fn runs_locally_selected_compatible_commands() {
    let plugin = r#"module.exports = class extends require('obsidian').Plugin {
      onload() { this.addCommand({ id:'count',name:'Count notes',
        callback: () => new (require('obsidian').Notice)(this.app.vault.getMarkdownFiles().length) }); }
    }"#;
    let notes = vec![json!({"file":{"path":"Math.md","name":"Math"}})];
    assert_eq!(plugin_command(plugin, "count", notes, Value::Null, None, None).unwrap(), [Output::Text { text: "1".into() }]);
    assert!(plugin_command(plugin, "missing", vec![], Value::Null, None, None).is_err());
}

#[test]
fn reads_offline_csv_and_markdown_with_async_dataview() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("School")).unwrap();
    std::fs::write(root.join("School/marks.csv"), "Subject,Mark\nOptics,5\n").unwrap();
    std::fs::write(root.join("Outline.md"), "# Outline").unwrap();
    std::fs::create_dir(root.join(".obsidian")).unwrap();
    std::fs::write(root.join(".obsidian/private.md"), "private").unwrap();
    let script = r#"
      const marks = await dv.io.csv('marks.csv');
      dv.paragraph(marks.first().Subject);
      dv.paragraph(await dv.io.load('../Outline'));
      dv.paragraph((await dv.io.load('../.obsidian/private.md')) === undefined);
      dv.paragraph((await dv.io.load('../../Outside.md')) === undefined);
    "#;
    let note = json!({"file":{"path":"School/Physics.md"}});
    let output = query(script, vec![], note, Some(root)).unwrap();
    let expected = ["Optics", "# Outline", "true", "true"].map(|text| Output::Text { text: text.into() });
    assert_eq!(output, expected);
}

#[test]
fn handles_task_queries_editor_proposals_and_layout_actions() {
    let rows = vec![json!({"file":{"path":"Math.md", "tasks":[
        {"path":"Math.md", "text":"Study", "completed":false},
        {"path":"Math.md", "text":"Submit", "completed":true}
    ]}})];
    let result = query("dv.taskList(dv.pages().file.tasks.where(task => !task.completed), false)", rows, Value::Null, None).unwrap();
    assert_eq!(result, [Output::List { items: vec!["[ ] Study".into()] }]);
    let editor = r#"module.exports = class extends require('obsidian').Plugin {
        onload() { this.addCommand({ id:'uppercase', name:'Uppercase note',
            editorCallback: editor => editor.setValue(editor.getValue().toUpperCase()) }); }
    }"#;
    let result = plugin_command(editor, "uppercase", vec![], Value::Null, Some("# Study".into()), None).unwrap();
    assert_eq!(result, [Output::Draft { text: "# STUDY".into() }]);
    let layout = r#"module.exports = class extends require('obsidian').Plugin {
        onload() { this.registerBasesView('agenda', { render(rows, dv, layout) {
            layout.button('Show items', 'show');
            if (layout.action === 'show') dv.list(rows.map(row => row.title));
        } }); }
    }"#;
    let result = plugin_layout(layout, "agenda", vec![json!({"title":"Math"})], "show", None).unwrap();
    assert_eq!(result, [
        Output::Action { label: "Show items".into(), action: "show".into() },
        Output::List { items: vec!["Math".into()] },
    ]);
}

#[test]
fn supports_extended_dataview_apis_and_obsidian_metadata_cache() {
    let rows = vec![
        json!({"file":{"path":"Index.md","name":"Index","folder":"","tags":["#hub"],"frontmatter":{"owner":"Ada"},"outlinks":[{"path":"Math.md","display":"Math"}]}}),
        json!({"file":{"path":"Math.md","name":"Math","folder":"","tags":["#stem"],"frontmatter":{"owner":"Euler"},"outlinks":[]}}),
    ];
    let script = r#"
      dv.paragraph(dv.pages("[[Math]]").map(p => p.file.name).join(","));
      dv.paragraph(dv.date("2024-03-01").plus(dv.duration("2 days")).toISODate());
      dv.paragraph(dv.markdownList(["A", "B"]));
    "#;
    let out = query(script, rows.clone(), Value::Null, None).unwrap();
    assert_eq!(out, [
        Output::Text { text: "Index".into() },
        Output::Text { text: "2024-03-03".into() },
        Output::Text { text: "- A\n- B".into() },
    ]);
    let plugin = r#"module.exports = class extends require('obsidian').Plugin {
      onload() {
        this.addCommand({
          id: 'meta',
          name: 'Inspect cache',
          callback: () => {
            const f = this.app.metadataCache.getFirstLinkpathDest('Index');
            const c = this.app.metadataCache.getFileCache(f);
            new (require('obsidian').Notice)(c.frontmatter.owner);
          }
        });
      }
    }"#;
    let out = plugin_command(plugin, "meta", rows, Value::Null, None, None).unwrap();
    assert_eq!(out, [Output::Text { text: "Ada".into() }]);
}


#[test]
fn dataviewjs_data_array_methods_never_recurse_and_handle_edge_cases() {
    let script = r#"
      const nums = dv.array([3, 1, 2, 2, 4]);
      dv.paragraph(nums.map(x => x * 2).filter(x => x >= 4).where(x => x <= 8).distinct().sort().join(','));
      dv.paragraph(dv.array([[1, [2]], [3]]).flat(2).reduce((a, b) => a + b, 0));
      dv.paragraph(nums.flatMap(x => [x, x * 10]).slice(0, 4).concat([99]).join(','));
      dv.paragraph([nums.includes(3), nums.some(x => x > 3), nums.every(x => x > 0), nums.find(x => x > 2), nums.findIndex(x => x === 4)].join('|'));
      dv.paragraph([nums.sum(), nums.avg(), nums.min(), nums.max(), nums.product(), nums.count()].join('|'));
      let acc = 0;
      nums.forEach(x => { acc += x; });
      dv.paragraph(acc);
      const grouped = dv.array([{k:'a', v:1}, {k:'b', v:2}, {k:'a', v:3}]).groupBy(x => x.k);
      dv.paragraph(grouped.map(g => g.key + ':' + g.rows.v.sum()).join(';'));
      const empty = dv.array([]);
      dv.paragraph([empty.sum(), empty.avg() === undefined, empty.min() === undefined, empty.max() === undefined, empty.count()].join('|'));
      dv.paragraph(dv.array(null).nonNull().count());
    "#;
    let out = query(script, vec![], Value::Null, None).unwrap();
    let texts: Vec<&str> = out.iter().map(|o| match o { Output::Text { text } => text.as_str(), _ => "" }).collect();
    assert_eq!(texts, vec![
        "4,6,8",
        "6",
        "3,30,1,10,99",
        "true|true|true|3|4",
        "12|2.4|1|4|48|5",
        "12",
        "a:4;b:2",
        "0|true|true|true|0",
        "0",
    ]);
    assert!(query("dv.array([1,2]).map((", vec![], Value::Null, None).is_err());
    assert!(query("throw new Error('boom')", vec![], Value::Null, None).is_err());
}
