from itertools import combinations_with_replacement as combos, combinations, product
import json

# Enumerate complete sets of feasible job starts, including deliberate idleness, by time.
letters = "ABCDEFGHI"
duration = dict(zip(letters, [4, 3, 5, 2, 4, 3, 2, 4, 1]))
edges = "AD AE BE BF CG DG EH FH GI HI".split()
deps = {k: {a for a, b in edges if b == k} for k in letters}
states = {("", ())}
for t in range(sum(duration.values()) + 1):
    if (letters, ()) in states:
        break
    future = set()
    for done, busy in states:
        active = {k for k, n in busy}
        ready = [
            k
            for k in letters
            if k not in done and k not in active and deps[k] <= set(done)
        ]
        for n in range(3 - len(busy)):
            for start in combinations(ready, n):
                if not (busy or start) or len((active | set(start)) & set("CEG")) > 1:
                    continue
                jobs = busy + tuple((k, duration[k]) for k in start)
                future.add(
                    (
                        "".join(sorted(done + "".join(k for k, v in jobs if v == 1))),
                        tuple(sorted((k, v - 1) for k, v in jobs if v > 1)),
                    )
                )
    states = future
assert (letters, ()) in states
data = dict(
    zip(
        letters,
        zip(
            [4, 3, 4, 3, 2, 3, 2, 2, 2],
            "1234 3456 5678 1278 1357 2468 158 267 348".split(),
        ),
    )
)
g = min(
    (sum(data[k][0] for k in s), "".join(s))
    for n in range(10)
    for s in combinations(letters, n)
    if all(sum(f in data[k][1] for k in s) >= 2 for f in "12345678")
)
h = next(
    (a, b)
    for a, b in combinations(combos(range(1, 9), 3), 2)
    if sum(a) == sum(b) and sum(i * i for i in a) == sum(i * i for i in b)
)
sites = dict(
    zip("ABCDEF", zip([4, 1, 3, 5, 2, 8], ["123", "14", "234", "124", "34", "1234"]))
)
i = min(
    (sum(sites[k][0] for k in p) + 3 * max(4 - len(sites[k][1]) for k in p), "".join(p))
    for p in combinations(sites, 2)
    if all(len(sites[k][1]) >= 3 for k in p)
)


def u(x, y):
    return [0, 5, 7][x + y] - 3 * x


profiles = list(product([0, 1], repeat=2))
ne = [(x, y) for x, y in profiles if u(x, y) >= u(1 - x, y) and u(y, x) >= u(1 - y, x)]


def total(p):
    return max(u(x, y) + u(y, x) for x, y in p)


waves = []
done = set()
while len(done) < 9:
    wave = "".join(
        k
        for k in letters
        if k not in done
        and all(
            a in done
            for a, b in "AB AC AD BD BE CD CF DG EG FH GH FI HI GI AI".split()
            if b == k
        )
    )
    waves.append(wave)
    done.update(wave)
assign = [s for s in product("ab", "ab", "bc", "cd") if len(set(s)) == 4]
forced = "".join(k for k, s in zip("RSTU", zip(*assign)) if len(set(s)) == 1)
print(
    json.dumps(
        dict(
            A=37 + 90,
            B=waves,
            C=t,
            D=forced,
            E="BDE",
            F="DF",
            G=g[1],
            H=h,
            I=i[::-1],
            J=[len(ne), total(ne), total(profiles)],
        )
    )
)
