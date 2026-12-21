// Synthetic stand-in for career-ops's provider registry (US-131).
const ashby = {
  id: 'ashby',
  async fetch(entry, ctx) {
    const { jobs } = await ctx.fetchJson(entry.careers_url);
    return jobs.map((j) => ({ title: j.title, url: j.jobUrl, company: j.company, location: j.location, workplaceType: j.workplaceType, description: j.text, postedAt: Date.parse(j.published) }));
  },
};
const jobbankca = { id: 'jobbankca', fetch: async () => [] };
export const loadProviders = async () => [ashby, jobbankca];
export const resolveProvider = (entry, providers) => ({ provider: providers.find((p) => p.id === entry.provider) });
