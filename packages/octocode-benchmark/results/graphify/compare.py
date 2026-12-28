"""Rebuild the fixed study. With --candidate, alternate the two frozen arms on each input."""
import argparse
from pathlib import Path
import build
import controls
import query
import score
import summary


def alternate(streams):
    """Advance once per project and round, alternating which package goes first."""
    streams = list(streams)
    finished = object()
    while True:
        cells = [next(stream, finished) for stream in streams]
        if not all(cell == cells[0] for cell in cells):
            raise ValueError(f"Unpaired trial: {cells}")
        if cells[0] is finished:
            return
        streams.reverse()


def run(work, cli, candidate=None, rounds=4):
    arms = [(work, cli)]
    if candidate:
        arms.append(candidate)
    inputs = build.corpus()
    for folder, _ in arms:
        (folder / "results").mkdir(parents=True)
    alternate(build.trials(folder, rounds, launcher, inputs) for folder, launcher in arms)
    alternate(query.trials(folder, folder / "results", 2, launcher) for folder, launcher in arms)
    for folder, launcher in arms:
        out = folder / "results"
        controls.main(folder, out, launcher)
        score.main(folder / "runs", out, rounds)
        summary.main(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path, help="Directory containing only pin.json")
    parser.add_argument("--cli", type=Path, default=build.CLI)
    parser.add_argument("--candidate", nargs=2, type=Path, metavar=("WORK", "CLI"))
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.rounds < 2:
        parser.error("Two query rounds require at least two build rounds")
    run(args.work.resolve(), args.cli.resolve(),
        tuple(p.resolve() for p in args.candidate) if args.candidate else None, args.rounds)
