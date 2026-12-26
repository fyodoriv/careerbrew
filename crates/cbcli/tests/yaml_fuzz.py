
import datetime, json, struct, sys, yaml

class Other(Exception):
    pass

def canon(v, seen=()):
    if v is None:
        return {"t": "null"}
    if isinstance(v, bool):
        return {"t": "bool", "v": v}
    if isinstance(v, int):
        return {"t": "int", "v": str(v)}
    if isinstance(v, float):
        return {"t": "float", "v": struct.pack(">d", v).hex()}
    if isinstance(v, str):
        if any("\ud800" <= c <= "\udfff" for c in v):
            raise Other("surrogate")
        return {"t": "str", "v": v}
    if isinstance(v, datetime.datetime):
        return {"t": "datetime", "v": v.isoformat()}
    if isinstance(v, datetime.date):
        return {"t": "date", "v": v.isoformat()}
    if id(v) in seen:
        raise Other("recursive")
    seen = seen + (id(v),)
    if isinstance(v, list):
        return {"t": "list", "v": [canon(x, seen) for x in v]}
    if isinstance(v, dict):
        return {"t": "map", "v": [[canon(k, seen), canon(x, seen)] for k, x in v.items()]}
    raise Other(type(v).__name__)

def answer(text, loader):
    try:
        return {"value": canon(yaml.load(text, Loader=loader))}
    except Other as e:
        return {"other": str(e)}
    except Exception as e:
        return {"error": type(e).__name__}


import itertools, multiprocessing, random

PARTS = ["a", "1", "~", '"x"', "[", "]", "{", "}", ",", ":", ": ", "?", "-", "|", ">", "&x", "*x", "!", "!!str", "<<", "#", "\n", "  "]

def line(ids):
    text = "".join(PARTS[i] for i in ids)
    pure, c = answer(text, yaml.SafeLoader), answer(text, yaml.CSafeLoader)
    same = pure == c and "error" in pure
    return json.dumps([ids, None, None] if same else [ids, pure, c])

def texts():
    for n in range(1, 6):
        for ids in itertools.product(range(len(PARTS)), repeat=n):
            yield list(ids)
    pick = random.Random(2381)
    for _ in range(2_000_000):
        yield [pick.randrange(len(PARTS)) for _ in range(6)]

if __name__ == "__main__":
    print(json.dumps(PARTS))
    with multiprocessing.Pool() as pool:
        for out in pool.imap(line, texts(), chunksize=2000):
            print(out)
