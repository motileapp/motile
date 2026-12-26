//! Keeping a referenced statement's value for an evaluation changes only the work: every program
//! is run beside one whose references are copies of the expression, worked out wherever they are.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::library::Env;
use crate::{Effects, Element, Library, NoForms, Runtime, Step, ToolError, Value, motile, serialize};

thread_local! {
    static COPYING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Whether references are lowered to copies on this thread now.
pub fn copying() -> bool {
    COPYING.get()
}

/// An environment no two readings of which are the same, which counts them.
#[derive(Default)]
struct Restless {
    readings: AtomicU64,
}

impl Restless {
    fn read(&self) -> f64 {
        self.readings.fetch_add(1, Ordering::Relaxed) as f64
    }
}

impl Env for Restless {
    fn now(&self) -> f64 {
        1_790_000_000_000.0 + self.read() * 50_000_000.0
    }

    fn random(&self) -> f64 {
        self.read() * 0.618_034 % 1.0
    }

    fn utc_offset_minutes(&self, _at: f64) -> f64 {
        self.read() % 7.0 * 60.0
    }
}

struct Side {
    runtime: Runtime,
    library: Arc<Library>,
    env: Arc<Restless>,
    copies: bool,
}

impl Side {
    fn new(copies: bool) -> Side {
        let mut library = motile::library();
        library
            .implement("Upper", |args| {
                CALLS.set(CALLS.get() + 1);
                Ok(Value::from(args.str("text").unwrap_or_default().to_uppercase()))
            })
            .unwrap();
        let library = Arc::new(library);
        let env = Arc::new(Restless::default());
        let runtime = Runtime::new(library.clone(), env.clone(), Arc::new(NoForms));
        Side { runtime, library, env, copies }
    }

    /// Everything the host sees after a call.
    fn after(&mut self, call: &dyn Fn(&mut Runtime) -> Effects) -> String {
        COPYING.set(self.copies);
        let effects = call(&mut self.runtime);
        COPYING.set(false);
        let program = self.runtime.program();
        let mut seen = format!(
            "render {} state {} errors {:?} timers {:?} cancel {:?}\n",
            effects.render, effects.state, effects.errors, effects.timers, effects.cancel
        );
        for call in &effects.calls {
            seen += &format!("call {} {} {} {}\n", call.id, call.tool, call.args.to_json_string(), call.mutation);
        }
        for event in &effects.events {
            seen += &format!("event {}\n", event.to_value().to_json_string());
        }
        seen += &format!("{:?}\n{:?}\n{:?}\n", program.errors, program.unresolved, program.orphans);
        for (name, value) in self.runtime.store().vars() {
            seen += &format!("{name} = {} at {}\n", value.to_json_string(), self.runtime.store().version(name));
        }
        if let Some(root) = self.runtime.root() {
            seen += &serialize(root, &self.library, None);
            element(root, &mut seen);
        }
        seen + &format!("\n{} readings", self.env.readings.load(Ordering::Relaxed))
    }
}

/// What serializing leaves out: the numbers as they are, the names and what is still partial.
fn element(element: &Element, seen: &mut String) {
    *seen += &format!("\n{} {:?} {}", element.component, element.statement, element.partial);
    for (name, value) in &element.props {
        *seen += &format!(" {name}:");
        describe(value, seen);
    }
}

fn describe(value: &Value, seen: &mut String) {
    match value {
        Value::Element(inner) => element(inner, seen),
        Value::Array(items) => items.iter().for_each(|item| describe(item, seen)),
        Value::Object(map) => map.values().for_each(|item| describe(item, seen)),
        Value::Plan(plan) => *seen += &format!("{} steps", plan.steps.len()),
        value => *seen += &format!("{value:?} "),
    }
}

/// The two ways of running a program, side by side.
struct Pair {
    shared: Side,
    copied: Side,
}

impl Pair {
    fn new() -> Pair {
        Pair { shared: Side::new(false), copied: Side::new(true) }
    }

    #[track_caller]
    fn both(&mut self, what: &str, call: &dyn Fn(&mut Runtime) -> Effects) {
        let (shared, copied) = (self.shared.after(call), self.copied.after(call));
        assert!(shared == copied, "{what}\n--- shared\n{shared}\n--- copied\n{copied}");
    }

    /// The program written `step` characters at a time.
    fn stream(&mut self, text: &str, step: usize) {
        for (end, _) in text.char_indices().step_by(step).skip(1) {
            self.both(&text[..end], &|runtime| runtime.set_text(&text[..end], false));
        }
        self.both(text, &|runtime| runtime.set_text(text, true));
    }

    /// Presses, inputs and tool answers, picked at random.
    fn use_it(&mut self, text: &str, times: u64) {
        let mut answered = 0;
        for turn in 0..times {
            let pick = turn.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 33;
            let mut controls = Vec::new();
            if let Some(root) = self.shared.runtime.root() {
                find_controls(&Value::Element(root.clone()), &mut Vec::new(), &mut controls);
            }
            if turn % 4 == 0 {
                answered += 1;
                let rows = r#"{"rows": [{"name": "a", "value": 4}, {"name": "b", "value": 2.5}], "total": 7}"#;
                let failed = turn % 12 == 8;
                self.both(text, &|runtime| {
                    let answer = Value::from_json_str(rows).unwrap();
                    runtime.tool_result(
                        answered,
                        if failed { Err(ToolError::Failed("offline".into())) } else { Ok(answer) },
                    )
                });
                self.both(text, &|runtime| runtime.timer(answered));
                continue;
            }
            if controls.is_empty() {
                continue;
            }
            let (path, prop, now) = &controls[pick as usize % controls.len()];
            let next = match now {
                None => {
                    self.both(text, &|runtime| runtime.press(path, prop));
                    continue;
                }
                Some(Value::Bool(on)) => Value::from(!on),
                Some(Value::Number(_)) => Value::from((pick % 23) as f64 / 2.0),
                Some(Value::Array(_)) => Value::Array(vec![Value::from("a")]),
                _ => Value::from(["a", "", "2"][pick as usize % 3]),
            };
            self.both(text, &|runtime| runtime.input(path, prop, next.clone()));
        }
    }
}

/// The actions and the bindings in a tree, with what a binding holds.
fn find_controls(value: &Value, path: &mut Vec<Step>, found: &mut Vec<(Vec<Step>, String, Option<Value>)>) {
    let mut inside = |step: Step, value: &Value| {
        path.push(step);
        find_controls(value, path, found);
        path.pop();
    };
    match value {
        Value::Element(element) => {
            element.props.iter().for_each(|(name, value)| inside(Step::Key(name.clone()), value));
            let plans = element.props.iter().filter(|(_, value)| matches!(value, Value::Plan(_)));
            found.extend(plans.map(|(name, _)| (path.clone(), name.clone(), None)));
            let bound = element.bindings.keys();
            found.extend(
                bound.map(|name| {
                    (path.clone(), name.clone(), Some(element.props.get(name).cloned().unwrap_or_default()))
                }),
            );
        }
        Value::Array(items) => {
            items.iter().enumerate().for_each(|(index, value)| inside(Step::Index(index), value));
        }
        Value::Object(map) => map.iter().for_each(|(key, value)| inside(Step::Key(key.clone()), value)),
        _ => {}
    }
}

const PROGRAMS: &[(&str, &str)] = &[
    (
        "each reference draws and tells the time by itself",
        "$n = 3\ndraw = @Random(1, 1000) + $n\nmore = [draw, @Pick([1, 2, 3, 4, 5]), @Shuffle([1, 2, 3, 4])]\nclock = @Now() + $n\nday = @Today() + $n\nroot = Col([Text(\"\" + draw + draw), Text(@Join(@Each([1, 2, 3], \"i\", draw + i + more[1]), \" \")), Text(clock + clock + day + day), Text(@Join(more[2], \"\") + @Join(more[2], \"\")), Slider($n, 0, 9)])",
    ),
    (
        "a date is read in the time zone of the moment",
        "$d = \"2026-03-01T22:00:00Z\"\nday = @FormatDate($d, \"datetime\")\ngap = @DaysBetween($d, \"2026-05-01\")\nroot = Col([Text(day + day), Text(\"\" + gap + gap), Input($d)])",
    ),
    (
        "each prop reports the error of what it reads",
        "$n = -4\nroot = Col([Text(\"\" + bad + bad), Badge(\"\" + worse), Text(\"\" + fine + fine), Slider($n, -9, 9)])\nbad = @Sqrt($n)\nworse = [bad, bad]\nfine = $n * 2",
    ),
    (
        "loop variables hide statements, and only where they are written",
        "$n = 1\ni = $n + 10\nsum = i + 1\nroot = Col([Col(@Each([1, 2], \"i\", Text(\"\" + i + sum))), Text(@Join(@Each([5, 6], \"sum\", @Join(@Each([sum, i], \"i\", i + sum), \",\")), \" \")), Col(@Each([1, 2], \"i\", Button(\"b\" + sum, @Set($n, sum + i)))), Slider($n, 0, 9)])",
    ),
    (
        "every step of an action sees what the ones before it set",
        "$a = 1\n$b = 0\n$c = 0\ntotal = $a * 10 + $b\nroot = Col([Button(\"\" + total, Action([@Set($a, total), @Set($b, total), @Set($c, total + total), @Run(save), @Reset($a), @Set($b, total)])), Text($a + \" \" + $b + \" \" + $c)])\nsave = Mutation(\"save\", {total: total, twice: [total, total]})",
    ),
    (
        "statements that use each other in a circle",
        "$n = 1\na = b + $n\nb = c + a\nc = [a, b, $n]\nd = d + $n\nroot = Col([Text(\"\" + a + a), Text(\"\" + b), Text(@Join(c, \"-\") + d), Slider($n, 0, 9)])",
    ),
    (
        "statements not written yet",
        "root = Col([Text(\"\" + total + total), Text(\"\" + @Count(rows)), never, Slider($n, 0, 9)])\ntotal = @Count(rows) * $n + (never == null ? 1 : 2)\nrows = @Each(source, \"r\", {name: r.name, twice: r.value * $n})\nsource = [{name: \"a\", value: 1}, {name: \"b\", value: 2}]\n$n = 2",
    ),
    (
        "a component or an action built twice is not the same one",
        "$n = 1\nbox = $n > 0 ? Text(\"\" + @Upper(\"a\" + $n)) : null\nact = @ToAssistant(\"\" + $n)\nroot = Col([Text(@Includes([box], box) ? \"same\" : \"other\"), Text(@Includes([act], act) ? \"same\" : \"other\"), box, Slider($n, 0, 9)])",
    ),
    (
        "queries, their defaults and a mutation's status",
        "$n = 1\nargs = {n: $n, m: [$n, $n]}\nrows = @Each(q.rows, \"r\", r.value * $n)\nq = Query(\"list\", args, {rows: [{value: $n}]}, 30)\nm = Mutation(\"make\", args)\nstate = m.status + $n\nroot = Col([Text(@Join(rows, \",\") + @Sum(rows)), Text(state + state), Button(\"Go\", Action([@Run(m), @Run(q)])), Slider($n, 0, 9)])",
    ),
    (
        "a prop checked through the object and the list it refers to",
        "$n = 4\npoint = {name: \"a\" + $n, value: $n}\npoints = [point, point, 7]\nroot = Col([Table([\"A\", \"B\"], [[point.name, $n], cells]), Text(\"\" + points[1].value), Slider($n, 0, 9), Map(@Each(points, \"p\", MapMarker(p.name, p.value, $n)))])\ncells = [$n, point.value]",
    ),
];

#[test]
fn sharing_changes_nothing_in_the_hard_cases() {
    for (what, text) in PROGRAMS {
        let mut pair = Pair::new();
        pair.stream(text, 1);
        let program = pair.shared.runtime.program();
        assert!(program.root.is_some() && program.errors.is_empty(), "{what}: {:?}", program.errors);
        pair.use_it(text, 40);
        // Patched, and patched back.
        let patched = crate::merge(text, "$n = 5\nextra = $n + 1");
        pair.both(what, &|runtime| runtime.set_text(&patched, true));
        pair.both(what, &|runtime| runtime.set_text(text, true));
    }
}

#[test]
fn sharing_changes_nothing_in_the_corpus() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/openui");
    let mut programs = 0;
    for file in fs::read_dir(corpus).unwrap() {
        let text = fs::read_to_string(file.unwrap().path()).unwrap();
        let mut pair = Pair::new();
        pair.stream(&text, 149);
        pair.use_it(&text, 10);
        programs += 1;
    }
    assert!(programs > 0);
}

#[test]
fn works_a_statement_out_once_however_often_it_is_used() {
    let text = "$n = 1\nroot = Col([Text(third), Text(third + third), Col(@Each([1, 2, 3, 4], \"i\", Text(third + i)))])\nthird = second + second\nsecond = first + first\nfirst = @Upper(\"a\" + $n)";
    let calls = |copies: bool| {
        CALLS.set(0);
        Side::new(copies).after(&|runtime| runtime.set_text(text, true));
        CALLS.get()
    };
    assert_eq!(calls(false), 1);
    assert_eq!(calls(true), 28);
}

#[test]
fn an_action_equals_the_same_one_written_out() {
    let mut runtime = Side::new(false).runtime;
    runtime.set_text("$n = 1\nroot = Col([Button(\"b\", @Set($n, next * 2))])\nnext = $n + 1", true);
    let effects = runtime.set_text("$n = 1\nroot = Col([Button(\"b\", @Set($n, ($n + 1) * 2))])", true);
    assert!(!effects.render);
}
