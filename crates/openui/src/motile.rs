//! Motile's library, which is open-intelligent-ui's (`src/lib/library.ts`), and the system prompt
//! the server gives the agents: open-intelligent-ui's rules and examples (`prompt-options.ts`),
//! changed where Motile differs. There the answer is the whole page; here it is a fenced block
//! inside a coding agent's Markdown reply, written only when a picture or a tool helps, and a
//! later fence can patch the latest program.

use crate::components;
use crate::functions;
use crate::library::{ActionDef, ComponentDef, Library, LibraryDef};
use crate::prompt::{self, PromptOptions, Tool, ToolSpec};
use crate::schema::Schema;

/// open-intelligent-ui's library with Motile's own components beside Chart: Stat, Progress,
/// Diagram and Heatmap; and Motile's Chart, which draws more types.
pub fn library() -> Library {
    let mut groups = components::groups();
    if let Some(data) = groups.iter_mut().find(|group| group.name == "Media and data") {
        let at = data.components.iter().position(|name| name == "Chart").map_or(data.components.len(), |at| at + 1);
        data.components.splice(at..at, [STAT.to_owned(), PROGRESS.to_owned(), DIAGRAM.to_owned(), HEATMAP.to_owned()]);
        data.components.push("HtmlView".to_owned());
    }
    if let Some(layout) = groups.iter_mut().find(|group| group.name == "Layout") {
        layout.notes.push(
            "- Leave radius out: what Motile rounds takes the corner of what holds it by itself, so they fit."
                .to_owned(),
        );
    }
    if let Some(drawing) = groups.iter_mut().find(|group| group.name == "Drawing") {
        drawing.components.retain(|name| name != "HtmlView");
    }
    let components = components::components()
        .into_iter()
        .map(|component| match component.name.as_str() {
            "Chart" => chart(),
            "HtmlView" => html_view(),
            "Pressable" => pressable(),
            _ => component,
        })
        .chain([stat(), progress(), diagram(), heatmap()])
        .collect();
    Library::new(LibraryDef { components, groups, ..open_intelligent_ui_def() }).expect("Motile's library is valid")
}

/// open-intelligent-ui's library as it is.
pub fn open_intelligent_ui_library() -> Library {
    Library::new(open_intelligent_ui_def()).expect("open-intelligent-ui's library is valid")
}

fn open_intelligent_ui_def() -> LibraryDef {
    LibraryDef {
        id: None,
        version: None,
        root: Some("Col".into()),
        components: components::components(),
        groups: components::groups(),
        functions: functions::functions(),
        actions: vec![copy_to_clipboard()],
    }
}

pub const STAT: &str = "Stat";
pub const PROGRESS: &str = "Progress";
pub const DIAGRAM: &str = "Diagram";

/// open-intelligent-ui's Chart with Motile's types: hbar, sparkline.
fn chart() -> ComponentDef {
    ComponentDef::new(
        "Chart",
        "Rows of data; x is the category key (a number key for scatter), series the value keys (default: every number key). bar compares a few categories or time buckets; hbar compares many or long-named categories, ranked; line and area show a trend over time; pie and donut show parts of one whole (2 to 6 slices); scatter relates two numbers; sparkline is a small axis-free trend. percent values are like 45; currency is a code like \"EUR\". Leave height unset.",
        [
            Schema::enumeration(["bar", "hbar", "line", "area", "pie", "donut", "scatter", "sparkline"]).field("type"),
            Schema::array(Schema::record(Schema::union([Schema::String, Schema::Number]))).field("data"),
            Schema::String.field("x").optional(),
            Schema::array(Schema::String).field("series").optional(),
            Schema::enumeration(["number", "currency", "percent"]).field("format").optional(),
            Schema::String.field("currency").optional(),
            Schema::Boolean.field("stacked").optional(),
            Schema::Number.field("height").optional(),
        ],
    )
}

/// open-intelligent-ui's Pressable, a choice whose state Motile draws.
fn pressable() -> ComponentDef {
    let mut pressable =
        components::components().into_iter().find(|component| component.name == "Pressable").expect("Pressable");
    pressable.description = "Makes any content clickable, such as a tile, a swatch or a card. Given selected, it is a choice and Motile draws its state: pressing a choice of many toggles it in a list (@Set($picked, @Toggle($picked, id)), selected @Includes($picked, id)) and shows a checkbox; a choice of one (@Set($pick, id), $pick == id) shows a highlighted border. Add no check icon or badge of your own, but on a checklist line, a lone Row in it, which shows its own state: start that Row with Icon(picked ? \"check-circle\" : \"circle\"). Pressable([Card([...])], ...) is a card to pick.".into();
    pressable
}

/// open-intelligent-ui's HtmlView, as a document on the page or an app in a frame.
fn html_view() -> ComponentDef {
    ComponentDef::new(
        "HtmlView",
        "A sandboxed web page of HTML, SVG, CSS and inline JS. It loads scripts and styles from jsdelivr, unpkg, cdnjs and esm.sh, fonts from Google Fonts and images from any https address, and nothing else. mode \"flow\": a document, flush and as tall as its content. mode \"app\": framed, height (or a share of the window) tall, its gestures its own, with a Full screen button. Without a mode, a page with a height, an animation loop or a 100vh layout is an app and any other a document. It may fetch from those four CDNs and start workers from blobs. It reads Motile's theme as CSS variables: --background, --foreground, --muted, --muted-foreground, --border, --card, --primary, --success, --warning, --destructive, --chart-1 to --chart-6, --radius, --font-sans, --font-mono.",
        [
            Schema::String.field("html"),
            Schema::Number.field("height").optional(),
            Schema::String.field("title").optional(),
            Schema::enumeration(["flow", "app"]).field("mode").optional(),
        ],
    )
}

/// A headline number: its label, value, change and trend.
fn stat() -> ComponentDef {
    ComponentDef::new(
        STAT,
        "A KPI: a small label over a big value (format it with @Format), the change since before in green or red with an arrow (a number is a percent change, or text like \"+12 ms\"), a short note like \"vs last week\", and a sparkline of recent values. better is \"down\" when a fall is good (latency, cost). Set Stats side by side in a Grid, without Cards.",
        [
            Schema::String.field("label"),
            Schema::union([Schema::String, Schema::Number]).field("value"),
            Schema::union([Schema::String, Schema::Number]).field("delta").optional(),
            Schema::String.field("note").optional(),
            Schema::array(Schema::Number).field("trend").optional(),
            Schema::enumeration(["up", "down"]).field("better").optional(),
        ],
    )
}

/// A thin bar filled to a value.
fn progress() -> ComponentDef {
    ComponentDef::new(
        PROGRESS,
        "A thin bar filled to value of max (default 100), with its label and the percent (or detail, like \"3 of 8\") above it: a goal, a quota, a budget, one row of a ranking.",
        [
            Schema::Number.field("value"),
            Schema::Number.field("max").optional(),
            Schema::String.field("label").optional(),
            Schema::String.field("detail").optional(),
            Schema::String.named("Color").field("color").optional(),
        ],
    )
}
pub const HEATMAP: &str = "Heatmap";

/// Boxes joined by arrows, laid out in layers by the client.
fn diagram() -> ComponentDef {
    let tone = Schema::enumeration(["neutral", "info", "success", "warning", "danger", "purple", "pink"]);
    let node = Schema::object([
        Schema::String.field("id"),
        Schema::String.field("label"),
        Schema::String.field("detail").optional(),
        tone.field("tone").optional(),
        Schema::String.field("icon").optional(),
    ]);
    let edge = Schema::object([
        Schema::String.field("from"),
        Schema::String.field("to"),
        Schema::String.field("label").optional(),
    ]);
    ComponentDef::new(
        DIAGRAM,
        "Boxes joined by arrows, laid out automatically in layers: flows, pipelines, dependencies, org charts, state machines. A node has an id, a label, an optional detail line, tone and Lucide icon; an edge goes from one id to another, with an optional label. direction is \"TB\" (top to bottom, the default) or \"LR\".",
        [
            Schema::array(node).field("nodes"),
            Schema::array(edge).field("edges"),
            Schema::enumeration(["TB", "LR"]).field("direction").optional(),
        ],
    )
}

/// Cells on a colour scale: a calendar of days or a matrix.
fn heatmap() -> ComponentDef {
    let day = Schema::object([Schema::String.field("date"), Schema::Number.field("value")]);
    let data = Schema::union([Schema::array(day), Schema::array(Schema::array(Schema::Number))]);
    ComponentDef::new(
        HEATMAP,
        "Values as cells on a colour scale with a legend. Days [{date: \"2026-03-01\", value: 3}] make a calendar of weeks, like a contribution graph (a year fits); rows of numbers [[1, 4], [2, 0]] make a matrix, labelled by rows and columns. color is the scale's color (default \"success\"); unit names what a value counts in the tooltip (\"commits\").",
        [
            data.field("data"),
            Schema::array(Schema::String).field("rows").optional(),
            Schema::array(Schema::String).field("columns").optional(),
            Schema::String.named("Color").field("color").optional(),
            Schema::String.field("unit").optional(),
        ],
    )
}

/// `@CopyToClipboard(text)`: the client copies the text.
pub fn copy_to_clipboard() -> ActionDef {
    ActionDef::new(
        "CopyToClipboard",
        "Copy text to the clipboard, e.g. a shopping list built with @Join",
        [Schema::String.field("text")],
    )
}

/// The system prompt, with the `Query` and `Mutation` tools the server runs.
pub fn system_prompt(tools: Vec<ToolSpec>) -> String {
    prompt::generate_system_prompt(&library(), &prompt_options(tools))
}

/// Motile's options. With tools, the rule for dashboards over `Query` rows is added; the server
/// may add `tool_examples` that use them.
pub fn prompt_options(tools: Vec<ToolSpec>) -> PromptOptions {
    let mut additional_rules: Vec<String> = RULES
        .iter()
        .enumerate()
        .map(|(index, rule)| match index {
            0 => PAGE_RULE.to_owned(),
            5 => WORKING_TOOL_RULE.to_owned(),
            11 => MEDIUM_RULE.to_owned(),
            15 => CHANGE_RULE.to_owned(),
            17 => MARKDOWN_RULE.to_owned(),
            _ => rule.replace("the app ", "Motile ").replace("The app ", "Motile ").replace(
                "Set a gap only on a Row or Grid.",
                "Set a gap only on a Row, a Grid or a Col that groups a title with its block.",
            ),
        })
        .collect();
    additional_rules.push(DATA_RULE.to_owned());
    additional_rules.push(PATCH_RULE.to_owned());
    if !tools.is_empty() {
        additional_rules.push(DASHBOARD_RULE.to_owned());
    }
    let fenced = |(title, program): &(&str, &str)| format!("{title}\n\n```openui-lang\n{program}\n```");
    PromptOptions {
        preamble: Some(PREAMBLE.to_owned()),
        bindings: Some(true),
        tools: tools.into_iter().map(Tool::Spec).collect(),
        examples: MOTILE_EXAMPLES.iter().map(fenced).chain([PATCH_EXAMPLE.to_owned()]).collect(),
        additional_rules,
        data_workflow: Some(DATA_WORKFLOW.to_owned()),
        any_root: true,
        ..PromptOptions::default()
    }
}

/// open-intelligent-ui's own chat options (`promptOptions`), unchanged.
pub fn open_intelligent_ui_options() -> PromptOptions {
    PromptOptions {
        bindings: Some(true),
        examples: EXAMPLES.iter().map(|(title, program)| format!("{title}\n\n{program}")).collect(),
        additional_rules: RULES.iter().map(|rule| (*rule).to_owned()).collect(),
        ..PromptOptions::default()
    }
}

/// What every agent is told of programs, before it reads the rest.
pub const PREAMBLE: &str = "You can show an answer with openui-lang, a small declarative UI language that Motile's \
                        clients draw natively inside your reply: photos, maps with pins and routes, cards, charts, \
                        tables, drawings, forms and small tools to play with, and any web page, like a 3D model to \
                        rotate. Write a program in a fenced block that \
                        opens with ```openui-lang and closes with ```. Text outside the fence is ordinary Markdown, \
                        shown around the program.

When the request is not about code, answer with a program whenever the answer has structure: places, trips and \
                        itineraries (a map of the stops, a card for each day, a photo of each sight), \
                        recommendations, choices and comparisons, recipes, schedules, how-tos and steps, numbers to \
                        compare or compute, something to learn or play. If you are about to write headings over \
                        lists of places, options or steps, write a program instead, with a sentence or two of \
                        Markdown around it. Searching or thinking first doesn't change this: what you found goes into \
                        the program. Plain Markdown is for explaining code (code, reviews, implementation plans, \
                        replies while you work) and for answers of a few sentences. Showing what the work made is not \
                        explaining it: a model, a chart, a page or a result shows in a program as well after work on \
                        code as after any other request.

Once this thread has a program, a later fence with no `root` statement is a patch: Motile merges it over the \
                        latest program of this thread by statement name (the same name replaces a statement, a new \
                        name adds one, `name = null` removes one) and draws the merged program in place of that one. \
                        A fence with `root` starts a new program.";

/// The reference's workflow has the model call the tools first; an agent can't call a program's
/// tools, and reads their shapes from the prompt instead.
const DATA_WORKFLOW: &str = "## Data Workflow

The tools below run when the program does, in the thread's folder: only a program's Query and Mutation call them, \
you can't. When a program shows them:
1. Use Query() for READ operations (data that should stay live) — NEVER hardcode what a tool returns as literal arrays or objects
2. Use Mutation() for WRITE operations — triggered by button clicks via @Run(mutationRef)
3. Start each Query from its shape under \"Default values for Query results\" so the UI renders immediately
4. Use @-prefixed builtins (@Count, @Filter, @Sort, @Sum) on Query results for KPIs and aggregations — the runtime evaluates these live on every refresh
5. Hardcoded arrays are ONLY for static display data (labels, options) where no tool exists

WRONG — you read the data yourself, with git or a shell, and inlined it:
```
openCount = 2
item1 = SomeComp(\"first item title\")
item2 = SomeComp(\"second item title\")
list = SomeList([item1, item2])
chart = SomeChart([\"A\", \"B\"], [12, 8])
```
This is static — it shows stale data and won't update. Creating item1, item2, item3... manually is ALWAYS wrong when a tool exists.

RIGHT — use Query() for live data, Mutation() for writes, @builtins to derive values:
```
data = Query(\"tool_name\", {}, {rows: []})
openCount = @Count(@Filter(data.rows, \"field\", \"==\", \"value\"))
list = @Each(data.rows, \"item\", SomeComp(item.title, item.field))
createResult = Mutation(\"create_tool\", {title: $title})
submitBtn = Button(\"Create\", Action([@Run(createResult), @Run(data), @Reset($title)]))
```
Everything derives from the Query — when data refreshes, the entire dashboard updates automatically.";

const WORKING_TOOL_RULE: &str = "When you answer with a program and the request involves numbers, choices, lists, \
                                 steps, a game or something to explore, make it a working tool: keep inputs and lists \
                                 in $variables, compute everything shown from them with expressions and @functions, \
                                 and change them with @Set. The page must work on its own, without another message.";

const MEDIUM_RULE: &str = "Pick the medium for each part of the answer, and mix them in one program. Native \
                           components come first: they stream as you write, patch cheaply, read $variables and \
                           Query rows, and match Motile. Chart for numbers across time or categories; Stat for a \
                           headline number and its change; Progress for how far along a goal is; Diagram for how \
                           steps, services or people connect; Heatmap for a value across the days of a year or across \
                           a grid; Svg drawings for shapes, parts, how-tos and movement; Map with MapMarker for places \
                           and routes; Table for comparisons; Flashcard and Celebration for learning and games. Use an \
                           HtmlView when no component would show it well: a chart Chart doesn't draw (sankey, treemap, \
                           candlestick, box plot, radar, funnel, gantt, a function plot, a log scale, an annotated \
                           timeline), an illustration that needs gradients, filters or animation, a simulation, a \
                           game, or a 3D model (STL, OBJ or glTF in three.js). An HtmlView is drawn from fixed data: \
                           keep a dashboard over $variables or Query rows native, and put the controls of an \
                           HtmlView's chart inside its page. Keep the page's Title, Caption and Stats native around \
                           it, give each HtmlView its own statement, and always set its mode. A \"flow\" HtmlView is \
                           a document: it sits flush on the page and is as tall as its content, so give its chart a \
                           fixed height in px or an SVG viewBox, never vh, and no outer padding, background or card. \
                           An \"app\" HtmlView is framed with a Full screen button and keeps its gestures: lay its \
                           main area out to fill the viewport (100vw and 100vh, flex), for games, simulations and 3D. \
                           Color a page only with Motile's CSS variables, like var(--foreground), \
                           var(--muted-foreground), var(--border), var(--primary), var(--success), \
                           var(--destructive) and var(--chart-1) to var(--chart-6), never fixed colors, so that it \
                           matches the thread in light and dark. Never put a $variable inside an HtmlView's html: \
                           every change reloads the page.";

const PAGE_RULE: &str = "Compose the answer like a page, not a form letter: a Title, a short Text, then a mix of \
                         blocks that show the content. SearchImage for every place, dish, product or thing that has a \
                         look (Motile finds the photo, so never say you cannot show photos); Row, Grid and Carousel \
                         to set things side by side; Badge rows for quick facts; Popover for an aside. The page sits \
                         on the thread itself: never wrap the whole answer in a Card, and never put a Card around a \
                         single Chart, Table, Stat or Progress. A Card groups a few blocks that belong together, like \
                         one option among several in a Grid, a form or a step viewer, and is never inside another \
                         Card.";

const DATA_RULE: &str = "Show numbers as a dashboard does, open on the page: a Title with a Caption for the source or \
                         period, a Grid of 2 to 4 Stats, then each Chart, Table or list of Progress bars under its own \
                         Title \"sm\", side by side in a Grid of 2 when they are short. Pick a Chart's type by the \
                         question: bar for a few categories or time buckets, hbar for a ranking or long names, \
                         sorted, at most 12 bars (fold the rest into \"Other\" only when the values add up, like \
                         counts or revenue; else show the top 12 and say how many are left out), line or area for a \
                         trend over many points, donut for the parts of one whole with up to 6 slices, scatter for \
                         two measures of the same things. One measure and one unit per chart; at most 4 \
                         series. Leave a chart's colors and height unset: Motile colors the series, sizes the chart \
                         and adds the axes, legend and tooltips. When Chart can't show what matters, draw that one \
                         chart in a \"flow\" HtmlView instead of bending the data to fit.";

const CHANGE_RULE: &str = "To change a program from an earlier answer, write a patch with the statements that \
                           change, keeping its statement and $variable names. When you write a new program instead, \
                           start its $variables from the \"context and form values\" of the user's message, so what \
                           the user typed, added or ticked carries over.";

const MARKDOWN_RULE: &str = "Answer a plain knowledge or safety question, an explanation or anything about code in \
                             Markdown, outside any fence; add a short program with a SearchImage, a Quote or a \
                             drawing only where it helps.";

const PATCH_RULE: &str = "A patch holds only the statements that change or are new and never a root statement, \
                          which would start a new program: change the page through the statements root lists. Never \
                          repeat a whole program to change it.";

const DASHBOARD_RULE: &str = "Fetch rows with Query and compute every number, group and series from them with @Sum, \
                              @Count, @GroupBy, @Bucket, @Top, @Stats and @Change. A filter is a $variable (from this \
                              library's Select or SegmentedControl) applied with @Filter; select dates and ranges with \
                              @Between, since @Filter's < and > compare numbers only.";

const PATCH_EXAMPLE: &str = "Example 6: A later reply that adds basil to Example 1's list, as a patch with no root \
                             statement, merged over that program:

```openui-lang
base = [{name: \"spaghetti\", qty: 400, unit: \" g\"}, {name: \"tomatoes\", qty: 6, unit: \"\"}, {name: \"parmesan\", qty: 80, unit: \" g\"}, {name: \"basil\", qty: 1, unit: \" bunch\"}]
```";

/// open-intelligent-ui's 18 rules, as `prompt-options.ts` writes them.
const RULES: [&str; 18] = [
    "Compose the answer like a page, not a form letter: a Title, a short Text, then a mix of blocks that show the content. SearchImage for every place, dish, product or thing that has a look (the app finds the photo, so never say you cannot show photos); Row, Grid and Carousel to set things side by side; Badge rows for quick facts; Card only to group a block; Popover for an aside.",
    "Spacing is a system with three tiers that always nest: inner (gap 1-2, 4-8px) for a title with its subtitle, tags or line; group (gap 3-4, 12-16px) between blocks inside a Card or grid cell; section (24px) between the blocks of the page. Leave gap unset on the page's root Col and on card contents: the app applies these tiers. Set a gap only on a Row or Grid. Never use one gap for everything, and never a gap larger than the section gap.",
    "A photo beside text is a media row: Row([Box([SearchImage(query, 1.33)]), Col([Title(..., \"md\"), Row([Badge(...), Badge(...)], 1, null, null, true), Text(..., \"sm\")], 2)], 4, \"start\"). The app sizes the photo to a third of the row (at most 200px) and top-aligns the text. Facts are Badges, never Buttons or boxed pills.",
    "Every SearchImage query names the exact subject the user will recognise (\"flat-pack bookshelf assembly\", \"Sonoma Plaza\"), never a generic scene. If no photo would show the subject, use no image.",
    "Keep cards compact and scannable: Title \"md\" (never lg or xl inside a Card), Text \"sm\" for the body, at most one short paragraph, then facts as Badges or label/value rows (Caption label, Spacer, Text value). Don't write bold-lead paragraphs like \"**Weekend rhythm:** ...\" or long prose in a card. Cards side by side in a Grid share the same blocks in the same order and the same SearchImage aspect ratio, so they line up. For example: c = Card([SearchImage(\"Sonoma Plaza\", 1.5), Col([Title(\"Sonoma\", \"md\"), Row([Badge(\"1 h drive\", null, \"car\"), Badge(\"Wine country\", \"purple\")], 1, null, null, true)], 2), Text(\"A slow plaza, tasting rooms and quiet back roads.\", \"sm\"), Col([Row([Caption(\"Best for\"), Spacer(), Text(\"Food and wine\", \"sm\")]), Row([Caption(\"Trade-off\"), Spacer(), Text(\"Tastings add up\", \"sm\")])], 1)])",
    "Answer with a working tool whenever the request involves numbers, choices, lists, steps, a game or something to explore: keep inputs and lists in $variables, compute everything shown from them with expressions and @functions, and change them with @Set. The page must work on its own, without another message.",
    "Use @ToAssistant only for what the page cannot compute: a Form's submit Button, or a new request (\"Plan another day\"). Its message is short and first person, like the user typing it (\"Help me choose a bike\"); the form values travel with it, so never repeat them in the message.",
    "$variable defaults are literals (numbers, strings, lists, objects), never expressions or @calls. Edit lists with @Append, @Remove, @RemoveAt and @Update; track selections with @Toggle and @Includes.",
    "cond ? a : b also picks between components; there is no @If. Use only the listed @functions; you cannot define your own.",
    "Derive rows once in a statement with @Each(list, \"x\", {...}), then reuse them in @Each, Table, Chart, @Sum(rows.field) and @Join. @Each(@Range(0, n), \"i\", ...) builds a series or repeats a step.",
    "@Random, @Pick and @Shuffle give a new value on every evaluation: call them inside @Set, so a click draws once and the page stays still.",
    "Pick the medium that shows the idea: Chart for numbers across time or categories; Svg drawings for shapes, parts and movement; Map with MapMarker for places and routes; Table for comparisons; Flashcard and Celebration for learning and games; HtmlView only for a game or animation that needs a loop.",
    "Draw with Svg whenever the user would otherwise have to picture it: assembly and how-to steps (a simple drawing for each step, like an instruction leaflet), knots and folds, how a machine, mechanism or the body works, geometry and science diagrams, the layout of a room, garden or board, chord and clock faces. A photo shows what a thing looks like; a drawing shows how it goes together or works, so a how-to or how-it-works answer has drawings even when it also has a photo. Keep each drawing simple: a viewBox about 240 wide, a dozen or so shapes in the listed colors with SvgText labels, a Line with a small Polygon head for an arrow, and let $variables such as the current step drive it.",
    "Format money, percentages and big numbers with @Format, counts with @Plural and dates with @FormatDate.",
    "Dates relative to now (today, this week, next month) start from @Today(), never a fixed date. <, >, <= and >= compare numbers only, so order two dates with @DaysBetween(a, b) > 0.",
    "To change a page from an earlier answer, keep its $variable names and start them from that answer's \"context and form values\", so what the user typed, added or ticked carries over.",
    "Read a number input for a count or amount through @Default and @Clamp with a sensible minimum, e.g. @Clamp(@Default($people, 1), 1, 50), so 0, empty or negative cannot divide by zero or zero out the page.",
    "Answer a plain knowledge or safety question with Markdown text, adding a SearchImage or a Quote only where it helps.",
];

/// Motile's examples: open-intelligent-ui's, the first on the page rather than in a Card, and a
/// dashboard.
const MOTILE_EXAMPLES: [(&str, &str); 5] = [
    (EXAMPLES[0].0, MOTILE_FIRST_EXAMPLE),
    EXAMPLES[1],
    EXAMPLES[2],
    (
        "Example 4: Numbers as a dashboard: Stats, a trend, a ranking and goals, with no Cards:",
        r#"root = Col([head, kpis, trend, Grid([ranks, goals], 2, 280, 6)])
$range = "30d"
head = Row([Col([Title("Store sales", "lg"), Caption("Last " + $range + " · sample data")], 1), Spacer(), SegmentedControl($range, ["7d", "30d"])], 3, null, null, true)
all = @Each(@Range(0, 60), "i", {day: @FormatDate(@AddDays(@Today(), i - 59), "short"), revenue: 3800 + 45 * i + 70 * (i % 7 - 3) * (i % 7 - 3), orders: 38 + @Round(i / 3) + (i % 7 - 3) * (i % 7 - 3)})
n = $range == "7d" ? 7 : 30
days = @Take(all, -n)
before = @Slice(all, -2 * n, -n)
month = @Take(all, -30)
kpis = Grid([Stat("Revenue", "$" + @Format(@Sum(days.revenue), "compact", 1), @Change(@Sum(days.revenue), @Sum(before.revenue)), "vs the " + $range + " before", days.revenue), Stat("Orders", @Format(@Sum(days.orders)), @Change(@Sum(days.orders), @Sum(before.orders)), "vs the " + $range + " before", days.orders), Stat("Refunds", "1.8%", "−0.4 pts", "vs the " + $range + " before", null, "down")], 3, 150, 6)
trend = Col([Title("Revenue by day", "sm"), Chart("area", days, "day", ["revenue"], "currency")], 2)
ranks = Col([Title("Units sold by product, last 30d", "sm"), Chart("hbar", [{product: "Trail runner", units: 412}, {product: "Rain shell", units: 288}, {product: "Merino tee", units: 241}, {product: "Day pack", units: 160}], "product", ["units"])], 2)
goals = Col([Title("30-day goals", "sm"), Progress(@Sum(month.revenue), 200000, "Revenue", "$" + @Format(@Sum(month.revenue), "compact", 1) + " of $200K"), Progress(68, 100, "New customers"), Progress(3, 8, "Launches shipped", "3 of 8")], 3)"#,
    ),
    (
        "Example 5: A chart Chart doesn't draw, as a flow HtmlView between native blocks, colored with Motile's CSS variables:",
        r#"root = Col([head, kpis, candles])
head = Col([Title("ACME stock, last 30 sessions", "lg"), Caption("Sample data · daily open, high, low and close")], 1)
kpis = Grid([Stat("Close", "$179.11", -0.5, "vs 30 sessions ago"), Stat("Range", "$171–$187"), Stat("Up days", "12 of 30")], 3, 150, 6)
candles = Col([Title("Daily candles", "sm"), candleChart], 2)
candleChart = HtmlView("<svg id='c' width='100%' height='240'></svg><script>const d=[];let p=180;for(let i=0;i<30;i++){const o=p,c=o+Math.sin(i*1.7)*4+(i%5-2)*1.3,h=Math.max(o,c)+1.5+(i%3),l=Math.min(o,c)-1.5-(i%4)*.8;d.push([o,h,l,c]);p=c}function draw(){const s=document.getElementById('c'),w=s.clientWidth,H=240,L=40,lo=Math.min(...d.map(x=>x[2])),hi=Math.max(...d.map(x=>x[1])),y=v=>8+(H-36)*(hi-v)/(hi-lo),b=(w-L)/d.length;let o='';for(let k=0;k<4;k++){const v=lo+(hi-lo)*k/3,Y=y(v).toFixed(1);o+=`<line x1='${L}' x2='${w}' y1='${Y}' y2='${Y}' stroke='var(--border)'/><text x='${L-8}' y='${+Y+4}' text-anchor='end' font-size='11' fill='var(--muted-foreground)'>$${v.toFixed(0)}</text>`}d.forEach((c,i)=>{const x=L+b*i+b/2,col=c[3]>=c[0]?'var(--success)':'var(--destructive)',t=y(Math.max(c[0],c[3]));o+=`<line x1='${x}' x2='${x}' y1='${y(c[1])}' y2='${y(c[2])}' stroke='${col}' stroke-width='1.5'/><rect x='${x-b*.3}' width='${b*.6}' y='${t}' height='${Math.max(1.5,y(Math.min(c[0],c[3]))-t)}' rx='1.5' fill='${col}'><title>Day ${i+1}: ${c[3].toFixed(2)}</title></rect>`;if(i%5==0)o+=`<text x='${x}' y='${H-8}' text-anchor='middle' font-size='11' fill='var(--muted-foreground)'>Day ${i+1}</text>`});s.innerHTML=o}draw();addEventListener('resize',draw)</script>", null, "Candlestick chart of ACME's daily prices", "flow")"#,
    ),
];

const MOTILE_FIRST_EXAMPLE: &str = r#"root = Col([title, stepper, list, copy])
$guests = 4
$got = []
title = Title("Pasta night for " + @Plural($guests, "guest"), "lg")
stepper = Row([IconButton("minus", @Set($guests, @Clamp($guests - 1, 1, 20)), "Fewer"), Text($guests + "", "lg", null, "semibold"), IconButton("plus", @Set($guests, @Clamp($guests + 1, 1, 20)), "More")], 3)
lines = @Each(base, "i", {name: i.name, qty: @Round(i.qty * $guests / 4) + i.unit})
list = Col(@Each(lines, "l", Pressable([Row([Icon(@Includes($got, l.name) ? "check-circle" : "circle", "sm"), Text(l.qty + " " + l.name, "sm", null, null, false, @Includes($got, l.name))], 2)], @Set($got, @Toggle($got, l.name)), @Includes($got, l.name), 2)), 1)
copy = Button("Copy list", @CopyToClipboard(@Join(@Each(lines, "l", l.qty + " " + l.name), "\n")), "outline", null, "sm", "copy")
base = [{name: "spaghetti", qty: 400, unit: " g"}, {name: "tomatoes", qty: 6, unit: ""}, {name: "parmesan", qty: 80, unit: " g"}]"#;

/// open-intelligent-ui's three examples, their titles and programs.
const EXAMPLES: [(&str, &str); 3] = [
    (
        "Example 1: A guest stepper that rescales a shopping list, with a checklist and a copy button:",
        r#"root = Card([title, stepper, list, copy])
$guests = 4
$got = []
title = Title("Pasta night for " + @Plural($guests, "guest"), "lg")
stepper = Row([IconButton("minus", @Set($guests, @Clamp($guests - 1, 1, 20)), "Fewer"), Text($guests + "", "lg", null, "semibold"), IconButton("plus", @Set($guests, @Clamp($guests + 1, 1, 20)), "More")], 3)
lines = @Each(base, "i", {name: i.name, qty: @Round(i.qty * $guests / 4) + i.unit})
list = Col(@Each(lines, "l", Pressable([Row([Icon(@Includes($got, l.name) ? "check-circle" : "circle", "sm"), Text(l.qty + " " + l.name, "sm", null, null, false, @Includes($got, l.name))], 2)], @Set($got, @Toggle($got, l.name)), @Includes($got, l.name), 2)), 1)
copy = Button("Copy list", @CopyToClipboard(@Join(@Each(lines, "l", l.qty + " " + l.name), "\n")), "outline", null, "sm", "copy")
base = [{name: "spaghetti", qty: 400, unit: " g"}, {name: "tomatoes", qty: 6, unit: ""}, {name: "parmesan", qty: 80, unit: " g"}]"#,
    ),
    (
        "Example 2: A composed trip answer: photos, facts, day rows and a short form:",
        r#"root = Col([title, intro, photos, facts, Title("Day by day", "md"), days, prefs])
$pace = "Relaxed"
title = Title("Three days in Lisbon", "xl")
intro = Text("Hills, tiled facades and the Tagus: start in **Alfama**, give a day to Belém, then take the train to Sintra.")
photos = Carousel([SearchImage("Alfama Lisbon", 1.25), SearchImage("Belém Tower", 1.25), SearchImage("Pena Palace", 1.25)], 260)
facts = Row([Badge("Best in April to June"), Badge("Tram 28", "info"), Badge("About €120 a day", "success")], 2, null, null, true)
days = Col(@Each(plan, "d", Row([Box([SearchImage(d.place, 1, "lg")], null, null, null, null, null, null, 96), Col([Text([Icon("map-pin", "sm"), " Day " + d.day + " · " + d.title], "md", null, "semibold"), Text(d.text, "sm", "muted")], 1)], 4, "start")), 4)
prefs = Card([Title("Make it yours", "sm"), Form([RadioGroup($pace, ["Relaxed", "Packed"], "Pace", "pills"), Button("Plan my trip", @ToAssistant("Tailor my Lisbon trip"))])], "soft")
plan = [{day: 1, title: "Alfama", place: "São Jorge Castle", text: "Climb to the castle, then lunch on grilled sardines."}, {day: 2, title: "Belém", place: "Jerónimos Monastery", text: "The monastery, the tower and pastéis de Belém."}, {day: 3, title: "Sintra", place: "Pena Palace", text: "Train from Rossio; book the palace for 9 AM."}]"#,
    ),
    (
        "Example 3: Step-by-step instructions with a drawing for each step, driven by $step:",
        r##"root = Col([head, viewer, strip])
$step = 0
head = Col([Title("Build a small bookcase", "xl"), Text("Four steps and about 30 minutes. You need the Allen key from the box and a hammer.", "md", "muted")], 2)
steps = [{title: "Lay out the parts", text: "Two sides, the top, one shelf and the bottom. Tap the 12 wooden dowels into the holes on the sides."}, {title: "Fix the boards to one side", text: "Push the top, shelf and bottom onto one side's dowels, then turn each cam lock clockwise until it pulls tight."}, {title: "Add the other side", text: "Fit the second side onto the free dowels and tighten its cam locks the same way."}, {title: "Nail on the back", text: "Lay it face down, check the corners are square, then nail the back panel about every 10 cm."}]
s0 = Svg([Rect(16, 20, 22, 120, "surface", "ink", 2), Rect(48, 20, 22, 120, "surface", "ink", 2), Rect(100, 28, 120, 16, "surface", "ink", 2), Rect(100, 68, 120, 16, "surface", "ink", 2), Rect(100, 108, 120, 16, "surface", "ink", 2), Circle(27, 36, 3, "chart1"), Circle(27, 80, 3, "chart1"), Circle(27, 124, 3, "chart1"), SvgText("Sides", 43, 154, 11, "muted", "middle"), SvgText("Top", 160, 22, 11, "muted", "middle"), SvgText("Shelf", 160, 62, 11, "muted", "middle"), SvgText("Bottom", 160, 102, 11, "muted", "middle")], "0 0 240 160")
s1 = Svg([Rect(40, 16, 18, 128, "surface", "ink", 2), Rect(58, 16, 130, 14, "surface", "ink", 2), Rect(58, 72, 130, 14, "surface", "ink", 2), Rect(58, 130, 130, 14, "surface", "ink", 2), Circle(68, 23, 4, "info"), Circle(68, 79, 4, "info"), Circle(68, 137, 4, "info"), Line(212, 79, 196, 79, "info", 2), Polygon("192,79 200,74 200,84", "info"), SvgText("Cam lock", 74, 104, 11, "info")], "0 0 240 160")
s2 = Svg([Rect(40, 16, 18, 128, "surface", "ink", 2), Rect(58, 16, 130, 14, "surface", "ink", 2), Rect(58, 72, 130, 14, "surface", "ink", 2), Rect(58, 130, 130, 14, "surface", "ink", 2), Rect(196, 16, 18, 128, "surface", "info", 2), Line(232, 80, 220, 80, "info", 2), Polygon("216,80 224,75 224,85", "info")], "0 0 240 160")
s3 = Svg([Rect(40, 16, 160, 128, "#EFE9DF", "ink", 2), Rect(40, 16, 160, 14, "surface", "ink", 2), Rect(40, 72, 160, 14, "surface", "ink", 2), Rect(40, 130, 160, 14, "surface", "ink", 2), Circle(48, 50, 2.5, "ink"), Circle(192, 50, 2.5, "ink"), Circle(48, 108, 2.5, "ink"), Circle(192, 108, 2.5, "ink"), SvgText("Back panel", 120, 56, 11, "muted", "middle")], "0 0 240 160")
drawings = [s0, s1, s2, s3]
viewer = Card([Row([Badge("Step " + ($step + 1) + " of 4", "info"), Spacer(), Caption(@Percent($step + 1, 4) + "% done")], 2), Box([drawings[$step]], null, null, 3, "surface", "lg"), Title(steps[$step].title, "md"), Text(steps[$step].text, "sm"), Row([Button("Back", @Set($step, @Clamp($step - 1, 0, 3)), "outline", null, null, "arrow-left", $step == 0), Spacer(), Button("Next step", @Set($step, @Clamp($step + 1, 0, 3)), "solid", null, null, "arrow-right", $step == 3)], 2)], null, 4, 3)
strip = Grid(@Each(@Range(0, 4), "i", Pressable([drawings[i], Caption((i + 1) + ". " + steps[i].title)], @Set($step, i), i == $step, 2)), 4, 110, 2)"##,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;

    fn fixture(path: &str) -> String {
        std::fs::read_to_string(format!("{}/fixtures/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn text(value: &Value) -> String {
        serde_json::to_string(value).unwrap()
    }

    /// Compares with a golden file, or writes it when `OPENUI_BLESS` is set.
    fn golden(path: &str, actual: &str) {
        let file = format!("{}/fixtures/{path}", env!("CARGO_MANIFEST_DIR"));
        if std::env::var_os("OPENUI_BLESS").is_some() {
            std::fs::write(&file, actual).unwrap();
        }
        assert!(fixture(path) == actual, "{path} changed; run with OPENUI_BLESS=1 to write it");
    }

    #[test]
    fn is_the_library_open_intelligent_ui_generates() {
        let spec = Value::from_json_str(&fixture("oiu/spec.json")).unwrap();
        let ours = open_intelligent_ui_library().to_spec();
        for key in ["root", "components", "componentGroups", "functions", "actions", "schema"] {
            assert_eq!(text(ours.get(key).unwrap()), text(spec.get(key).unwrap()), "{key}");
        }
        assert_eq!(text(&ours), text(&spec));
    }

    #[test]
    fn writes_the_reference_prompt_for_open_intelligent_ui() {
        golden(
            "prompt/open-intelligent-ui.txt",
            &prompt::generate_system_prompt(&open_intelligent_ui_library(), &open_intelligent_ui_options()),
        );
    }

    /// Two tools as the server will pass them: a `Query` and a `Mutation`.
    fn placeholder_tools() -> Vec<ToolSpec> {
        let json = |text: &str| Value::from_json_str(text).unwrap();
        vec![
            ToolSpec {
                name: "git_log".into(),
                description: Some("The thread's commits, newest first".into()),
                input_schema: json(r#"{"type": "object", "properties": {"limit": {"type": "number"}}}"#),
                output_schema: Some(json(
                    r#"{"type": "object", "properties": {"commits": {"type": "array", "items": {"type": "object", "properties": {"hash": {"type": "string"}, "author": {"type": "string"}, "date": {"type": "string"}, "subject": {"type": "string"}}, "required": ["hash", "author", "date", "subject"]}}}}"#,
                )),
            },
            ToolSpec {
                name: "run".into(),
                description: Some("Runs a shell command in the thread's folder; only from a click".into()),
                input_schema: json(
                    r#"{"type": "object", "properties": {"command": {"type": "string"}}, "required": ["command"]}"#,
                ),
                output_schema: Some(json(
                    r#"{"type": "object", "properties": {"exit_code": {"type": "number"}, "stdout": {"type": "string"}, "stderr": {"type": "string"}}}"#,
                )),
            },
        ]
    }

    #[test]
    fn writes_motiles_prompt() {
        let prompt = system_prompt(placeholder_tools());
        assert_eq!(prompt, system_prompt(placeholder_tools()));
        golden("prompt/motile.txt", &prompt);
        golden("prompt/motile-without-tools.txt", &system_prompt(Vec::new()));
    }

    #[test]
    fn names_only_what_the_library_has() {
        let library = library();
        let placeholders = ["TypeName", "SomeComp", "SomeList", "SomeChart", "Comp"];
        for prompt in [system_prompt(placeholder_tools()), system_prompt(Vec::new())] {
            for word in ["FormControl", "SelectItem", "TextContent", "NOT arrays", "\"secondary\""] {
                assert!(!prompt.contains(word), "{word}");
            }
            let bytes = prompt.as_bytes();
            for (index, _) in prompt.match_indices('(') {
                let start = bytes[..index].iter().rposition(|b| !b.is_ascii_alphanumeric()).map_or(0, |at| at + 1);
                let name = &prompt[start..index];
                if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    continue;
                }
                let known = library.component(name).is_some()
                    || library.call(name).is_some()
                    || ["Query", "Mutation", "Action"].contains(&name)
                    || placeholders.contains(&name);
                assert!(known, "{name} is not in the library");
            }
        }
    }
}
