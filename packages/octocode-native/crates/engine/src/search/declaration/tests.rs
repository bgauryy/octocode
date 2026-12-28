use super::*;

fn rank(line: &str, token: &str) -> u32 {
    line_rank(line.as_bytes(), line.find(token).expect("token in line"))
}

#[test]
fn a_declared_name_ranks_as_a_declaration_and_code_or_prose_does_not() {
    for line in [
        "pub fn parse_config(path: &str) {",
        "    pub(crate) async fn parse_config() {",
        "export default function parse_config() {",
        "def parse_config(path):",
        "class parse_config:",
        "let mut parse_config = 1;",
        "#define parse_config 1",
    ] {
        assert_eq!(rank(line, "parse_config"), DECLARATION_RANK, "{line}");
    }
    for line in [
        "let cfg = parse_config(path);",
        "impl Parser for parse_config {",
        "parse_config();",
        "#[derive(parse_config)]",
        "fn load(x: &'a str) -> Config { parse_config(x) }",
        "// parse_config reads the file",
        "    /// Calls parse_config.",
        " * parse_config is here",
        "# parse_config in python",
        "-- parse_config in sql",
        "let label = \"parse_config\";",
        "let label = \"a \\\" parse_config\";",
        "let x = 1; // parse_config",
        "const s = `${a} parse_config`;",
    ] {
        assert_eq!(rank(line, "parse_config"), 0, "{line}");
    }
}

/// C-family declarations name no keyword: modifiers, a type, then the
/// name (`public static <T> T firstNonNull(`, `private final long size =`).
/// A Go method's receiver sits between `func` and its name.
#[test]
fn typed_member_and_receiver_declarations_are_declarations() {
    for (line, token) in [
        (
            "  public static <T> T firstNonNull(@Nullable T first, @Nullable T second) {",
            "firstNonNull",
        ),
        (
            "  private final long maximumSize = UNSET_INT;",
            "maximumSize",
        ),
        ("    @Override public String toString() {", "toString"),
        (
            "static int parse_config(const char *path) {",
            "parse_config",
        ),
        ("  public CacheBuilder(Ticker ticker) {", "CacheBuilder"),
        ("  private readonly scene = new Scene();", "scene"),
        (
            "func (ng *Engine) exec(ctx context.Context) error {",
            "exec",
        ),
        ("func NewEngine(opts EngineOpts) *Engine {", "NewEngine"),
    ] {
        assert_eq!(rank(line, token), DECLARATION_RANK, "{line}");
    }
    for (line, token) in [
        ("    return firstNonNull(a, b);", "firstNonNull"),
        ("  public void run() { firstNonNull(x); }", "firstNonNull"),
        (
            "  public static <T> T firstNonNull(@Nullable T first) {",
            "first)",
        ),
        ("    this.maximumSize = maximumSize;", "maximumSize"),
        (
            "func (ng *Engine) exec(ctx context.Context) error {",
            "Engine",
        ),
        ("  static_assert(parse_config(x));", "parse_config"),
    ] {
        assert_ne!(rank(line, token), DECLARATION_RANK, "{line}");
    }
}

/// A line tells its declaration's name by the word its head introduces, or
/// as its one identifier; beside another word the name could be, it does not.
#[test]
fn a_line_tells_the_name_only_when_no_other_word_could_be_it() {
    for (line, name) in [
        ("pub(crate) fn merge<T>(a: T) -> T {", "merge"),
        ("export default class Merge extends Base {", "Merge"),
        ("impl Config {", "Config"),
        ("func (r *T) Merge(x int) {", "Merge"),
        ("public static <T> T merge(T a) {", "merge"),
        ("const $get = helper;", "$get"),
        ("fn größe_λ() {", "größe_λ"),
        ("  inner() {", "inner"),
        ("  Red,", "Red"),
        ("## Design notes", "Design notes"),
    ] {
        assert!(tells_name(line, name), "{line}");
    }
    for (line, name) in [
        ("impl Display for Config {", "Config"),
        ("typedef struct Foo Bar;", "Bar"),
        ("export { foo as bar };", "bar"),
        ("other(inner: string) {}", "other"),
        ("const alpha = 1, beta = 2;", "beta"),
        ("const [state, setState] = useState(0);", "state"),
        ("fn merge_all() {", "merge"),
        ("export default () => {", "anonymous"),
        ("fn () {", ""),
    ] {
        assert!(!tells_name(line, name), "{line}");
    }
}

/// A search that is a declaration head names its last word; the walk that
/// marks a hit line `declaration` decides, so modifiers, annotations, `mut`
/// and a Go receiver lead to the name as they do on a source line.
#[test]
fn a_declaration_head_names_its_last_word() {
    for (head, name) in [
        ("fn merge", "merge"),
        ("pub fn push_warnings", "push_warnings"),
        ("pub(crate) fn walk_builder", "walk_builder"),
        ("pub async fn run", "run"),
        ("export default class Merge", "Merge"),
        ("async def handler", "handler"),
        ("let mut limit", "limit"),
        ("@Override public String toString", "toString"),
        ("func (r *Engine) exec", "exec"),
        ("func (Engine) exec", "exec"),
        ("#define MAX_DEPTH", "MAX_DEPTH"),
        ("  fn  spaced  ", "spaced"),
    ] {
        assert_eq!(declared_name(head), Some(name), "{head}");
        // The same text on a source line is the declaration the search names.
        assert_eq!(rank(head, name), DECLARATION_RANK, "{head}");
    }
    // A head written up to its signature's opening names the identifier its
    // last word starts with.
    for (head, name) in [
        ("pub fn walk_builder(", "walk_builder"),
        ("fn apply<T>(", "apply"),
        ("def handler(self", "handler"),
    ] {
        assert_eq!(declared_name(head), Some(name), "{head}");
    }
    for text in [
        "merge",
        "pub fn",
        "foo bar",
        "pub use merge",
        "let x = 1",
        "class Foo extends Bar",
        "impl Parser for Config",
        "return merge",
        "",
    ] {
        assert_eq!(declared_name(text), None, "{text}");
    }
}

/// A line declares a name when one whole-word occurrence of it is the name
/// its declaration introduces: never a use, a longer identifier holding it,
/// or a mention in a comment.
#[test]
fn a_line_declares_a_name_only_where_its_declaration_introduces_it() {
    for (line, declares) in [
        ("pub fn add_hints<I>(row: &mut Value, hints: I)", true),
        ("export function parseEnv(text: string) {", true),
        ("        add_hints(row, hints);", false),
        ("pub fn add_hints_first(row: &mut Value)", false),
        ("/// Like [`add_hints`], but first.", false),
        ("let add = add_hints;", false),
    ] {
        let name = if line.contains("parseEnv") {
            "parseEnv"
        } else {
            "add_hints"
        };
        assert_eq!(declares_name(line, name), declares, "{line}");
    }
    assert!(!declares_name("fn x() {}", ""));
}
