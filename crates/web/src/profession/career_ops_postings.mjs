// Reads raw postings through the installed career-ops checkout. careerbrew owns no board reader:
// career-ops's own providers fetch and parse every board (docs/career-ops.md, "Raw postings").
//
//   node career_ops_postings.mjs <career-ops checkout>   (request on stdin, result on stdout, both JSON)
//
// Request: {entries: [portals.yml rows], phrases: ["ai engineer"], hn_months: 3}
// Result:  {boards: [{name, provider, read, error}], postings: [...], hn: [...], hn_months: [...]}
//
// Five small additions, each a gap in career-ops v1.41.0:
// - its Ashby reader keeps one pay range per posting, so the per-region tiers come from the reply it fetched;
// - its Hacker News reader keeps the first line of the newest thread only, so the full comments of
//   `hn_months` threads are read here, with its own comment parser;
// - Job Bank Canada resets career-ops's custom TLS connection, and its reader drops the salary, so that one
//   fixed host is read with Node's own fetch (career-ops still builds the URL, waits 5 s and parses the feed);
// - its HTML-to-text step joins a whole posting into one line, so line breaks are kept here: a rule must see
//   which heading a line stands under;
// - only postings whose title holds every word of a phrase are returned (a board can be 60 MB).
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const HN = 'https://hn.algolia.com/api/v1';
const HN_NAME = 'Hacker News: Who is hiring?';
const home = process.argv[2];
const load = (file) => import(pathToFileURL(path.join(home, 'providers', file)).href);
const [{ loadProviders, resolveProvider }, { makeHttpCtx }, hackernews] = await Promise.all([load('_registry.mjs'), load('_http.mjs'), load('hackernews.mjs')]);

let input = '';
for await (const chunk of process.stdin) input += chunk;
const request = JSON.parse(input);
const phrases = request.phrases.map((p) => p.toLowerCase().split(/\s+/));
const wanted = (text) => {
  const low = String(text || '').toLowerCase();
  return phrases.some((words) => words.every((w) => low.includes(w)));
};
const why = (err) => String(err?.status || err?.code || err?.name || 'error');

// A provider prints its warnings with console.*; stdout carries the result only.
console.log = console.info = console.warn = (...args) => console.error(...args);

const providers = await loadProviders(path.join(home, 'providers'));
const boards = [];
const postings = [];

function payTiers(tiers) {
  const base = (tiers || []).flatMap((t) => (t.components || []).map((c) => ({ ...c, region: t.title || '' })));
  return base
    .filter((c) => c.compensationType === 'Salary' && c.interval === '1 YEAR' && (c.minValue || c.maxValue))
    .map((c) => ({ region: c.region, currency: c.currencyCode || '', min: c.minValue || c.maxValue, max: c.maxValue || c.minValue }));
}

// career-ops collapses white space, so a mark that is not white space stands before each block tag until it is done.
const BREAK = '\uE000';
function markBreaks(value) {
  if (typeof value === 'string') return value.replace(/(?:<|&lt;)(?=\/?(?:p|div|li|ul|ol|h[1-6]|br|tr)\b)/gi, `${BREAK}$&`);
  if (Array.isArray(value)) return value.map(markBreaks);
  return value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, markBreaks(v)])) : value;
}
const withBreaks = (text) => text.replace(new RegExp(`\\s*${BREAK}[\\s${BREAK}]*`, 'g'), '\n').trim();

const YEARLY = { hour: 2080, week: 52, biweek: 26, month: 12, annual: 1, year: 1 };

/** Job Bank writes "$33.08 to $40.00 hourly" in a feed entry: a yearly range in Canadian dollars, or null. */
function jobBankSalary(entry) {
  const text = /Salary:<\/strong>\s*([^<\]]+)/i.exec(entry)?.[1] || '';
  const times = YEARLY[/\b(biweek|hour|week|month|annual|year)/i.exec(text)?.[1]?.toLowerCase()];
  const amounts = [...text.matchAll(/\$\s?([\d,]+(?:\.\d+)?)/g)].map((m) => Number(m[1].replace(/,/g, '')) * times);
  return times && amounts.length ? { min: Math.min(...amounts), max: Math.max(...amounts), currency: 'CAD' } : null;
}

async function board(row) {
  // Greenhouse leaves the text out of a very large board unless it is asked for the wanted titles only.
  const entry = /greenhouse/i.test(`${row.provider || ''} ${row.api || ''} ${row.careers_url || ''}`) ? { ...row, greenhouse: { ...row.greenhouse, fetchDetails: true } } : row;
  const provider = resolveProvider(entry, providers)?.provider;
  if (!provider) {
    boards.push({ name: entry.name, provider: '', read: 0, error: 'no career-ops provider' });
    return;
  }
  const tiers = new Map();
  const salaries = new Map();
  const ctx = makeHttpCtx();
  ctx.titleWanted = wanted;
  const fetchJson = ctx.fetchJson;
  ctx.fetchJson = async (url, opts) => {
    const reply = await fetchJson(url, opts);
    if (provider.id === 'ashby' && Array.isArray(reply?.jobs)) for (const j of reply.jobs) tiers.set(j.jobUrl, j.compensation?.compensationTiers);
    return markBreaks(reply);
  };
  if (provider.id === 'jobbankca') {
    ctx.fetchText = async (url) => {
      const reply = await fetch(url, { redirect: 'error', signal: AbortSignal.timeout(30_000) });
      if (!reply.ok) throw Object.assign(new Error(`HTTP ${reply.status}`), { status: reply.status });
      const xml = await reply.text();
      for (const [e] of xml.matchAll(/<entry\b[\s\S]*?<\/entry>/gi)) salaries.set(/href="([^"]+)"/.exec(e)?.[1], jobBankSalary(e));
      return xml;
    };
  }
  try {
    const jobs = await provider.fetch(entry, ctx);
    boards.push({ name: entry.name, provider: provider.id, read: jobs.length, error: '' });
    for (const j of jobs.filter((x) => wanted(x.title))) {
      postings.push({
        source: provider.id,
        company: j.company || '',
        title: j.title,
        url: j.url,
        location: provider.id === 'jobbankca' ? `${j.location || ''}, Canada` : j.location || '',
        workplace: j.workplaceType || '',
        text: withBreaks(j.description || ''),
        posted_ms: j.postedAt ?? null,
        salary: j.salary || salaries.get(j.url) || null,
        pay_tiers: payTiers(tiers.get(j.url)),
      });
    }
  } catch (err) {
    boards.push({ name: entry.name, provider: provider.id, read: 0, error: why(err) });
  }
}

const queue = [...request.entries];
const worker = async () => {
  while (queue.length) await board(queue.shift());
};
await Promise.all(Array.from({ length: 8 }, worker));

const hn = [];
const months = [];
try {
  if (request.hn_months > 0) {
    const ctx = makeHttpCtx();
    const found = await ctx.fetchJson(`${HN}/search_by_date?tags=story,author_whoishiring&hitsPerPage=60`);
    const threads = (found.hits || []).filter((h) => /who is hiring/i.test(h.title || '')).slice(0, request.hn_months);
    for (const t of threads) {
      const month = String(t.created_at || '').slice(0, 7);
      const item = await ctx.fetchJson(`${HN}/items/${encodeURIComponent(t.objectID)}`, { maxBytes: 64 * 1024 * 1024 });
      const posts = (item.children || []).filter((c) => c?.text && !c.deleted && !c.dead);
      months.push({ month, posts: posts.length });
      for (const c of posts) {
        const text = c.text.replace(/<p>/gi, '\n').replace(/<[^>]+>/g, ' ');
        if (!wanted(text)) continue;
        const url = `https://news.ycombinator.com/item?id=${c.id}`;
        const parsed = hackernews.parseHnComment(c.text, url);
        hn.push({ month, url, company: parsed?.company || '', title: parsed?.title || '', text });
      }
    }
    boards.push({ name: HN_NAME, provider: 'hackernews', read: months.reduce((n, m) => n + m.posts, 0), error: '' });
  }
} catch (err) {
  boards.push({ name: HN_NAME, provider: 'hackernews', read: 0, error: why(err) });
}
process.stdout.write(JSON.stringify({ boards, postings, hn, hn_months: months }));
