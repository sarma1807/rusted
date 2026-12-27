# Language files

Each file describes one language. To add one, write `<id>.toml` here and add
its id to the list in `../src/languages.rs`. `cargo test -p editor-syntax`
checks all files.

Top level: `name`, `extensions`, `files` (whole file names), `interpreters`
(programs of a `#!` line), `starts_with` (lowercase start of the first line),
`comment` (starts a line comment), `ignore_case`, `base` (another language
whose words and contexts are taken over; own contexts replace them).

`[words]` lists words by style. Rules with `words = true` look them up.

`[contexts.NAME]` describes a part of the text, starting in `main`:

- `style`: for text that no rule matches.
- `one_line = true`: ends with the line, unless it ends in a backslash.
- `until`: pattern before which the context ends, even inside other contexts.
- `embed`: language used inside this context.
- `close`: text that ends the context, where `%` stands for what the first
  group of the rule that entered it matched. With `close_line = true` it must
  be alone on its line.
- `rules`: tried in order at each place. Each is `{ include = "context" }` or
  - `match`: regular expression (Rust `regex` syntax, on bytes; no
    look-ahead). Matches within one line; `^` is the start of the line.
  - `style`, or `groups`: one style for each group. With groups, reading goes
    on right after the last group, so text after it acts as look-ahead. An empty group, as in `()\}`, reads
    nothing: with `pop` it lets the outer context handle the text.
  - `words = true`: use the style from `[words]` if the text is listed.
  - `push = "context"` enters a context, `pop = true` leaves the current one;
    both together replace it. `next_line = true` enters at the next line.
