// Synthetic stand-in for career-ops's comment parser (US-131).
export const parseHnComment = (text) => {
  const parts = text.split('<p>')[0].split('|').map((p) => p.trim());
  return parts.length > 1 ? { company: parts[0], title: parts[1] } : null;
};
