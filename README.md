# clon

Clon Locates Obvious Nonsense

## Algorithm

Clon implements the anti-unification algorithm for clone detection described in:

"Duplicate code detection using anti-unification"
Peter E. Bulychev & Marius Minea
Spring Young Researchers Colloquium on Software Engineering (2008)

This approach detects structural duplicates by identifying code fragments where one can be obtained from another by replacing subtrees in the Abstract Syntax Tree.

## Install

The toolchain is managed with [mise](https://mise.jdx.dev).

```sh
mise install
mise exec -- cargo install --path .
```

## Usage

```sh
clon src/
```

Clon scans the given files and directories and prints one line for each pair of clones:

```
src/models.py:407-416 src/models.py:490-499 distance=2 size=21
```

Each side is `file:first line-last line`. `distance` counts the names and constants
that differ between the two fragments; 0 means the fragments are identical apart from
comments and layout. `size` counts the leaves of the pattern the fragments share, where each place they
differ counts as one leaf.

Inside a Git repository, Clon skips what `.gitignore` excludes. Elsewhere it reads no
`.gitignore` file. A file you name on the command line is scanned even if `.gitignore`
excludes it, and a parse error in it fails the run.

To leave files out, give `--exclude` a pattern in `.gitignore` syntax. Repeat the
option for more patterns. A pattern also applies to the files and directories named on
the command line:

```sh
clon . --exclude tests --exclude migrations --exclude '*_pb2.py'
```

Clon exits with status 1 if it could not read or parse a file. It names each such
file on standard error and still reports the clones in the rest.

### Reports

| Option | Output |
| --- | --- |
| `--html FILE` | Both fragments of each pair side by side, with the differences marked |
| `--cpd-output FILE` | PMD CPD XML, for CI tools that read that format |
| `--sort size` | Largest clones first; the default order is by file and line |

### Thresholds

| Option | Default | Meaning |
| --- | --- | --- |
| `--distance-threshold` | 9 | Report a pair only if its distance is below this |
| `--min-lines` | 5 | Report a pair only if its larger fragment spans at least this many lines |
| `--size-threshold` | 20 | Report a pair only if its size is at least this |
| `--clustering-threshold` | 10 | Highest cost at which a statement joins an existing cluster |
| `--hashing-depth` | 3 | Statements are compared only if their trees agree down to this depth |

A name or constant that differs adds about 2 to the distance, but each distinct
replacement counts once, however often it repeats: a variable renamed at twenty places
adds about 2. The default therefore reports fragments with up to four distinct
replacements. Below size 20 most pairs are a
few similar lines that are not worth merging. Raise `--size-threshold` for a
shorter report; lower it, together with `--distance-threshold`, to see small clones
too.

## Languages

Clon supports Python. Import statements are ignored.

A language is a [tree-sitter](https://tree-sitter.github.io) grammar plus one
`LangSpec` entry in `src/lang.rs`, which names the node kinds that hold statement
sequences. The detector itself knows no language.

## Development

```sh
mise run test        # tests
mise run lint        # rustfmt and clippy
mise run fullcheck   # both; run this before a commit
mise run coverage    # line coverage of the tests
mise run mutants     # mutation tests; takes a few minutes
mise run parity      # compare results with the original Clone Digger
```

`parity` runs the original Clone Digger in Docker on part of the Python 2.7 standard
library and prints how many clone pairs the two tools share. It runs clon with the
original's thresholds, distance 5 and size 5. It needs Docker, network
access and `python3`.

## License

MIT. Clon is written from the paper alone and contains no code from Clone Digger.
