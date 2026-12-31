//! Writes C functions that jump through tables in many ways. Every one reads steps from a list until the step
//! that ends it, so it always ends.

use std::fmt::Write;

/// Numbers that only depend on the seed.
pub struct Generator(u64);

impl Generator {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % limit
    }

    fn pick<'text>(&mut self, texts: &[&'text str]) -> &'text str {
        texts[usize::try_from(self.below(texts.len() as u64)).unwrap()]
    }

    /// One source file with this many functions, `generated_0` and so on.
    pub fn functions(&mut self, count: usize) -> String {
        let mut text = PRELUDE.to_owned();
        for number in 0..count {
            self.function(number, &mut text);
        }
        text
    }

    fn function(&mut self, number: usize, text: &mut String) {
        // Made for one caller, gcc builds the place in the table into it, and has to form its address there.
        writeln!(
            text,
            "static __attribute__((noinline)) long look_{number}(const void *q, long n) \
             {{ return look(q, n) + 1; }}"
        )
        .unwrap();
        writeln!(
            text,
            "long generated_{number}(const unsigned char *p, long n, struct context *c) {{"
        )
        .unwrap();
        let prologue = self.pick(&[
            "",
            "",
            "",
            "n ^= 5;",
            "n = helper(n, 3);",
            "long k = c->extra; n += k;",
        ]);
        let form = self.below(10);
        let dispatch = match form {
            0..=3 => self.labels(text),
            4..=7 => self.distances(text),
            _ => {
                self.switch(text, prologue);
                return;
            }
        };
        // Each step goes back to one jump, or has its own.
        let next = if self.below(3) == 0 {
            &dispatch
        } else {
            "goto more;"
        };
        let mut steps = [
            format!("add: n += {}; {next}", self.below(9)),
            format!("mix: n ^= p[0] * {}; {next}", self.below(9) + 2),
            format!(
                "turn: {} {next}",
                self.pick(&[
                    "n = n * 5 + 1;",
                    "n = helper(n, 2);",
                    "c->extra += n;",
                    &format!("n = look_{number}(t + 2, n);"),
                    // Nothing has to be saved for these, so the loop can begin with the function.
                    &format!("return look_{number}(t, n) + 1;"),
                    &format!("return look_{number}(t + 1, n) + 1;"),
                    &format!("return look_{number}(t + 2, n) + 1;"),
                    &format!("return look_{number}(t + 3, n) + 1;"),
                ])
            ),
            format!("done: {}", self.pick(ENDS)),
        ];
        for last in (1..steps.len()).rev() {
            let other = usize::try_from(self.below(last as u64 + 1)).unwrap();
            steps.swap(last, other);
        }
        writeln!(
            text,
            "  {prologue}\nmore:\n  {dispatch}\n{}\n}}",
            steps.join("\n")
        )
        .unwrap();
    }

    /// The labels of the steps from 1 on, in an order that the program never sees: step 1 ends.
    fn order(&mut self) -> [&'static str; 5] {
        let others = ["add", "mix", "turn", "more"];
        let first = usize::try_from(self.below(4)).unwrap();
        // `more` reads the next step at once.
        [
            "done",
            others[first],
            others[(first + 1) % 4],
            others[(first + 2) % 4],
            others[(first + 3) % 4],
        ]
    }

    fn labels(&mut self, text: &mut String) -> String {
        let order = self.order();
        let list = |before: &str, after: &str| {
            order
                .map(|label| format!("{before}&&{label}{after}"))
                .join(", ")
        };
        let writable = self.pick(&["const", "const", ""]);
        let step = self.pick(&["*p++", "*p++", "*p++ & 7", "(unsigned)*p++"]);
        let (table, place) = match self.below(8) {
            0 => (
                format!("static void *{writable} t[] = {{{}}};", list("", "")),
                format!("t[({step}) - 1L]"),
            ),
            1 => (
                format!("static void *{writable} t[] = {{0, {}}};", list("", "")),
                format!("t[{step}]"),
            ),
            2 => (
                format!(
                    "static const struct {{ long k; void *l; }} t[] = {{{{0, 0}}, {}}};",
                    list("{7, ", "}")
                ),
                format!("t[{step}].l"),
            ),
            3 => (
                format!(
                    "static const struct {{ void *l; long k, m; }} t[] = {{{{0, 0, 0}}, {}}};",
                    list("{", ", 7, 9}")
                ),
                format!("t[{step}].l"),
            ),
            4 => {
                let mut reversed = order;
                reversed.reverse();
                let list = reversed.map(|label| format!("&&{label}")).join(", ");
                writeln!(text, "  static void *const t[] = {{{list}}};").unwrap();
                return format!("{{ void *const *q = t + 5; q -= {step}; goto **q; }}");
            }
            5 => (
                format!(
                    "static void *const t[] = {{0, {}}}; static void *const u[] = {{0, {}}};",
                    list("", ""),
                    list("", "")
                ),
                format!("(n & 1 ? t : u)[{step}]"),
            ),
            6 => {
                writeln!(text, "  static void *const t[] = {{0, {}}};", list("", "")).unwrap();
                return format!("{{ long s = {step}; goto *t[s]; }}");
            }
            _ => (
                format!("static void *const t[] = {{0, 0, 0, {}}};", list("", "")),
                format!("(t + 3)[({step}) - 1]"),
            ),
        };
        writeln!(text, "  {table}").unwrap();
        self.jump(&place)
    }

    /// Jumps to an address at once, or keeps it somewhere first.
    fn jump(&mut self, address: &str) -> String {
        match self.below(8) {
            0 => format!("{{ void *volatile kept = {address}; goto *kept; }}"),
            1 => format!("{{ c->next = {address}; goto *c->next; }}"),
            2 => format!("{{ void *l = {address}; n++; goto *l; }}"),
            _ => format!("goto *{address};"),
        }
    }

    fn distances(&mut self, text: &mut String) -> String {
        let order = self.order();
        let base = self.pick(&["add", "mix", "done", "more", "turn"]);
        let type_ = self.pick(&["int", "int", "int", "long"]);
        let writable = self.pick(&["const", "const", ""]);
        let list = |before: &str, after: &str| {
            order
                .map(|label| format!("{before}&&{label} - &&{base}{after}"))
                .join(", ")
        };
        let step = self.pick(&["*p++", "*p++", "*p++ & 7", "(unsigned)*p++"]);
        // A number that is no distance, and a test that it is not used.
        let marker = self.pick(&["0", "-2147483647 - 1", "2147483647"]);
        let distance = match self.below(6) {
            0 => {
                writeln!(
                    text,
                    "  static {writable} {type_} t[] = {{{}}};",
                    list("", "")
                )
                .unwrap();
                format!("t[({step}) - 1L]")
            }
            1 => {
                writeln!(
                    text,
                    "  static const struct {{ {type_} d; int k; }} t[] = {{{{0, 1}}, {}}};",
                    list("{", ", 1 << 30}")
                )
                .unwrap();
                format!("t[{step}].d")
            }
            2 => {
                let (first, rest) = (
                    order[0],
                    order[1..]
                        .iter()
                        .map(|label| format!("&&{label} - &&{base}"))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                writeln!(text, "  static {writable} {type_} t[] = {{{marker}, &&{first} - &&{base}, {marker}, {rest}}};").unwrap();
                let jump = self.jump(&format!("(&&{base} + d)"));
                return format!(
                    "{{ long s = {step}; {type_} d = t[s + (s > 1)]; if (d == {marker}) return n; {jump} }}"
                );
            }
            3 => {
                let mut reversed = order;
                reversed.reverse();
                let list = reversed
                    .map(|label| format!("&&{label} - &&{base}"))
                    .join(", ");
                writeln!(text, "  static const {type_} t[] = {{{list}}};").unwrap();
                let jump = self.jump(&format!("(&&{base} + *q)"));
                return format!("{{ const {type_} *q = t + 5; q -= {step}; {jump} }}");
            }
            _ => {
                // With an entry in front, all words lead somewhere, as in most real tables.
                let first = self.pick(&["&&done - &&", "&&done - &&", ""]);
                let first = match first {
                    "" => marker.to_owned(),
                    done => format!("{done}{base}"),
                };
                writeln!(
                    text,
                    "  static {writable} {type_} t[] = {{{first}, {}}};",
                    list("", "")
                )
                .unwrap();
                format!("t[{step}]")
            }
        };
        self.jump(&format!("(&&{base} + {distance})"))
    }

    fn switch(&mut self, text: &mut String, prologue: &str) {
        let end = self.pick(ENDS);
        let loop_ = self.pick(&["for (;;)", "while (1)"]);
        writeln!(text, "  {prologue}\n  {loop_} switch (*p++) {{").unwrap();
        for case in 2..6 + self.below(5) {
            let step = match self.below(6) {
                0 => "continue;".to_owned(),
                1 => format!("n += {}; break;", self.below(99)),
                2 => "n = helper(n, 4); continue;".to_owned(),
                3 => format!("n ^= p[0] << {}; break;", self.below(5)),
                4 => "n = n * 3 + 1; /* fall through */".to_owned(),
                _ => format!("n -= {};  continue;", self.below(99)),
            };
            writeln!(text, "    case {case}: {step}").unwrap();
        }
        writeln!(text, "    default: {end}\n  }}\n}}").unwrap();
    }
}

const ENDS: &[&str] = &[
    "return n;",
    "return n;",
    "return n * 7;",
    "return helper(n, 1);",
    "return c->call(p, n, c);",
    "return c->object->methods[2](p, n, c);",
    "return calls[n & 3](p, n, c);",
];

const PRELUDE: &str = "
struct context;
typedef long function(const unsigned char *, long, struct context *);
struct object { function *const *methods; };
struct context { function *call; const struct object *object; void *next; long extra; };
static long after_a(const unsigned char *p, long n, struct context *c) { return n + 11 + c->extra; }
static long after_b(const unsigned char *p, long n, struct context *c) { return n - 13; }
static function *const methods[] = {after_b, after_a, after_b, after_a};
static function *const calls[] = {after_a, after_b, after_b, after_a};
static const struct object object = {methods};
__attribute__((noinline)) long helper(long n, long k) { __asm__ volatile (\"\"); return n * k + 1; }
__attribute__((noinline)) long look(const unsigned char *q, long n) { __asm__ volatile (\"\"); return n + *q; }
void prepare(struct context *c) { c->call = after_a; c->object = &object; c->next = 0; c->extra = 3; }
";
