"""Synthetic fixtures for the US-125 story (tests/e2e/us-125-card-refresh.sh).

deck <folder>        write two public cards that ask the same thing
public-id <question> print the public id of a question
private-id <word>    print the private card id whose question holds the word
drift                bring back a private card the refresh deleted, as a Notion import would
"""

import sys
from pathlib import Path

import yaml

from careerbrew import paths, store
from careerbrew.tutor import cards, public

EXPLANATION = "\n\n".join(f"{s}\n" + " ".join(["word"] * 40) for s in public.SECTIONS)


def _card(question: str, answer: str) -> dict:
    return {"id": f"kb-{public.qhash(question)}", "question": question, "answer": answer, "topic": "computer science", "tags": ["heap"], "explanation": EXPLANATION, "match": [], "prompt": "x"}


def main(argv: list[str]) -> int:
    cmd, arg = argv[0], (argv[1] if len(argv) > 1 else "")
    if cmd == "deck":
        folder = Path(arg)
        folder.mkdir(parents=True, exist_ok=True)
        rows = [_card("What is a heap?", "A tree where each parent is ordered before its children."), _card("What is a binary heap", "A heap stored in an array.")]
        (folder / "computer-science.yaml").write_text(yaml.safe_dump({"cards": rows}, sort_keys=False))
    elif cmd == "public-id":
        print(f"kb-{public.qhash(arg)}")
    elif cmd == "private-id":
        print(next(cid for cid, c in cards.all_cards().items() if not cid.startswith("kb-") and arg in c["question"]))
    elif cmd == "drift":
        path = paths.sub("tutor", "decks") / "mine.yaml"
        rows = (store.read_yaml(path, {}) or {}).get("cards", [])
        cards.write_deck("mine", rows + [{"id": "mine-back", "question": "What is a heap?", "answer": "Back again."}])
        ledger = paths.sub("tutor", "card-refresh.json")
        data = store.read_json(ledger, {})
        data["cards"]["mine-back"] = {"action": "delete", "rules": data["rules"]}
        store.write_json(ledger, data)
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
