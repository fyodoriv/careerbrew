// Synthetic stand-in for career-ops's provider registry (US-131).
// Like career-ops's reader: tags go, and all white space collapses, so a posting in HTML becomes one line.
const htmlToText = (html) => {
  const text = html.replace(/&lt;/g, '<').replace(/&gt;/g, '>');
  return /<\w/.test(text) ? text.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim() : text;
};
const ashby = {
  id: 'ashby',
  async fetch(entry, ctx) {
    const { jobs } = await ctx.fetchJson(entry.careers_url);
    return jobs.map((j) => ({ title: j.title, url: j.jobUrl, company: j.company, location: j.location, workplaceType: j.workplaceType, description: htmlToText(j.text), postedAt: Date.parse(j.published) }));
  },
};
// Like career-ops's reader: one feed request per keyword, and the salary is dropped.
const jobbankca = {
  id: 'jobbankca',
  async fetch(entry, ctx) {
    const out = [];
    for (const keyword of entry.jobbankca.keywords) {
      const xml = await ctx.fetchText(`https://www.jobbank.gc.ca/jobsearch/feed/jobSearchRSSfeed?${new URLSearchParams({ searchstring: keyword })}`);
      for (const [e] of xml.matchAll(/<entry>[\s\S]*?<\/entry>/g)) {
        const field = (name) => new RegExp(`${name}:</strong> ([^<]+)`).exec(e)[1];
        out.push({ title: /<title>([^<]+)/.exec(e)[1], url: /href="([^"]+)"/.exec(e)[1], company: field('Employer'), location: field('Location') });
      }
    }
    return out;
  },
};
export const loadProviders = async () => [ashby, jobbankca];
export const resolveProvider = (entry, providers) => ({ provider: providers.find((p) => p.id === entry.provider) });
