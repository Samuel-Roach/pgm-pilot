//! A catalogue of PGM modules and their elements: what each field means, what
//! kind of value it takes, which children an element can have, and a template
//! for adding a new one. The forms in the app are built from it.
//!
//! It is a guide, not a validator: anything in a map.xml that the catalogue
//! doesn't know is still shown and editable as plain attributes and text.
//! Templates may contain `{id}` (a fresh id) and `{team}` (the first team).

use crate::pgm::Namespace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Bool,
    /// A duration such as `30s`, `5m` or `1h30m`.
    Duration,
    /// `x,y,z`.
    Vector,
    /// The id of a team, region, filter or kit.
    Ref(Namespace),
    /// A comma-separated list of ids.
    Refs(Namespace),
    /// A chat colour such as `red` or `dark_aqua`.
    ChatColor,
    /// A dye colour such as `light blue` or `lime`.
    DyeColor,
    /// A block or item name, such as `iron sword`.
    Material,
    Choice(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ElementSpec {
    pub name: &'static str,
    /// The parent elements this spec is for, separated by `|`; `None` matches any parent.
    pub parent: Option<&'static str>,
    pub label: &'static str,
    pub fields: &'static [Field],
    /// What the element's text holds, for elements like `<lives>3</lives>`.
    pub text: Option<Kind>,
    /// Children that can be added from the form.
    pub children: &'static [&'static str],
    /// A new element, written without indentation.
    pub template: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Players,
    Objectives,
    Rules,
    Items,
    World,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Players => "Players",
            Group::Objectives => "Objectives",
            Group::Rules => "Rules & scoring",
            Group::Items => "Items",
            Group::World => "World",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ModuleSpec {
    pub tag: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub about: &'static str,
    /// The module element's own fields, such as `<wools craftable="false">`.
    pub fields: &'static [Field],
    pub text: Option<Kind>,
    pub children: &'static [&'static str],
    pub template: &'static str,
}

const fn f(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field { name, kind, about }
}

use Kind::*;
use Namespace::{Filter as F, Kit as K, Region as R, Team as T};

pub const CHAT_COLORS: &[&str] = &[
    "black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue",
    "green", "aqua", "red", "light_purple", "yellow", "white",
];

pub const DYE_COLORS: &[&str] = &[
    "white", "orange", "magenta", "light blue", "yellow", "lime", "pink", "gray", "silver", "cyan", "purple", "blue",
    "brown", "green", "red", "black",
];

const ARMOR: &[Field] = &[
    f("material", Material, "Armour material, e.g. leather helmet"),
    f("team-color", Bool, "Dye leather armour in the team's colour"),
    f("color", Text, "Leather colour as hex, e.g. ff0000"),
    f("unbreakable", Bool, "Never wears out"),
    f("enchantment", Text, "e.g. protection:2"),
    f("locked", Bool, "Players can't take it off"),
];

const OBJECTIVE_COMMON: &[Field] = &[
    f("required", Bool, "Must be completed to win"),
    f("show", Bool, "Shown on the scoreboard"),
];

static MODULES: &[ModuleSpec] = &[
    ModuleSpec {
        tag: "spawns",
        label: "Spawns",
        group: Group::Players,
        about: "Where each team spawns, with which kit, facing which way. The default spawn is for observers.",
        fields: &[],
        text: None,
        children: &["spawn", "default"],
        template: "<spawns>\n</spawns>",
    },
    ModuleSpec {
        tag: "respawn",
        label: "Respawn",
        group: Group::Players,
        about: "How long dead players wait and how they come back.",
        fields: &[
            f("delay", Duration, "Time before a player can respawn"),
            f("auto", Bool, "Respawn without clicking"),
            f("blackout", Bool, "Blind players while they wait"),
            f("spectate", Bool, "Let dead players fly around while waiting"),
            f("message", Text, "Shown while waiting"),
        ],
        text: None,
        children: &[],
        template: "<respawn delay=\"3s\"/>",
    },
    ModuleSpec {
        tag: "kits",
        label: "Kits",
        group: Group::Players,
        about: "Items, armour and effects given to players. Spawns, regions and kill rewards apply kits by id.",
        fields: &[],
        text: None,
        children: &["kit"],
        template: "<kits>\n</kits>",
    },
    ModuleSpec {
        tag: "classes",
        label: "Classes",
        group: Group::Players,
        about: "Kits players choose for themselves with /class.",
        fields: &[f("family", Text, "Group of classes players pick from")],
        text: None,
        children: &["class"],
        template: "<classes family=\"default\">\n</classes>",
    },
    ModuleSpec {
        tag: "wools",
        label: "Wools",
        group: Group::Objectives,
        about: "Capture the Wool: take each wool from its room and place it on your monument. Settings here apply to every wool.",
        fields: &[f("craftable", Bool, "Players may craft wool"), f("team", Ref(T), "Team for every wool inside")],
        text: None,
        children: &["wool"],
        template: "<wools>\n</wools>",
    },
    ModuleSpec {
        tag: "destroyables",
        label: "Monuments (destroyables)",
        group: Group::Objectives,
        about: "Destroy the Monument: break enough of the enemy's blocks.",
        fields: &[],
        text: None,
        children: &["destroyable"],
        template: "<destroyables>\n</destroyables>",
    },
    ModuleSpec {
        tag: "cores",
        label: "Cores",
        group: Group::Objectives,
        about: "Destroy the Core: make the enemy's core leak lava far enough.",
        fields: &[],
        text: None,
        children: &["core"],
        template: "<cores>\n</cores>",
    },
    ModuleSpec {
        tag: "flags",
        label: "Flags",
        group: Group::Objectives,
        about: "Capture the Flag: carry a flag from its post into a net.",
        fields: &[],
        text: None,
        children: &["flag"],
        template: "<flags>\n</flags>",
    },
    ModuleSpec {
        tag: "control-points",
        label: "Control points",
        group: Group::Objectives,
        about: "Hold areas to own them; owners score over time.",
        fields: &[],
        text: None,
        children: &["control-point"],
        template: "<control-points>\n</control-points>",
    },
    ModuleSpec {
        tag: "hills",
        label: "Hills",
        group: Group::Objectives,
        about: "King of the Hill: control points that score while held.",
        fields: &[],
        text: None,
        children: &["hill"],
        template: "<hills>\n</hills>",
    },
    ModuleSpec {
        tag: "score",
        label: "Score",
        group: Group::Rules,
        about: "Points for kills, deaths and scoreboxes, and the score that wins.",
        fields: &[],
        text: None,
        children: &["limit", "kills", "deaths", "box", "mercy"],
        template: "<score>\n    <kills>1</kills>\n</score>",
    },
    ModuleSpec {
        tag: "blitz",
        label: "Blitz",
        group: Group::Rules,
        about: "Players have a limited number of lives.",
        fields: &[f("broadcastLives", Bool, "Announce lives left")],
        text: None,
        children: &["lives"],
        template: "<blitz>\n    <lives>1</lives>\n</blitz>",
    },
    ModuleSpec {
        tag: "time",
        label: "Time limit",
        group: Group::Rules,
        about: "How long the match lasts and what happens when time runs out.",
        fields: &[
            f("result", Text, "Who wins at the end: a team id, tie, or objectives"),
            f("show", Bool, "Show the countdown"),
            f("overtime", Duration, "Extra time while an objective is being taken"),
            f("max-overtime", Duration, "Longest overtime"),
        ],
        text: Some(Duration),
        children: &[],
        template: "<time>10m</time>",
    },
    ModuleSpec {
        tag: "rage",
        label: "Rage",
        group: Group::Rules,
        about: "One-hit kills with any sword or fully drawn bow.",
        fields: &[],
        text: None,
        children: &[],
        template: "<rage/>",
    },
    ModuleSpec {
        tag: "filters",
        label: "Filters",
        group: Group::Rules,
        about: "Named conditions (team, material, objective state…) used by regions, kits and objectives.",
        fields: &[],
        text: None,
        children: &["team", "all", "any", "not", "material", "void", "carrying"],
        template: "<filters>\n</filters>",
    },
    ModuleSpec {
        tag: "regions",
        label: "Regions",
        group: Group::World,
        about: "Named areas, and <apply> rules that use filters in them. Draw shapes in Regions mode.",
        fields: &[],
        text: None,
        children: &["cuboid", "rectangle", "cylinder", "circle", "sphere", "block", "point", "union", "intersect", "complement", "negative", "apply"],
        template: "<regions>\n</regions>",
    },
    ModuleSpec {
        tag: "item-mods",
        label: "Item mods",
        group: Group::Items,
        about: "Changes items wherever they appear: chests, drops, crafting and kits. Each rule matches some materials and modifies them, e.g. makes iron tools unbreakable.",
        fields: &[],
        text: None,
        children: &["rule"],
        template: "<item-mods>\n</item-mods>",
    },
    ModuleSpec {
        tag: "hunger",
        label: "Hunger",
        group: Group::Players,
        about: "Whether players' food bar goes down. Turn depletion off for maps without food.",
        fields: &[],
        text: None,
        children: &["depletion"],
        template: "<hunger>\n<depletion>off</depletion>\n</hunger>",
    },
    ModuleSpec {
        tag: "disabledamage",
        label: "Disabled damage",
        group: Group::Rules,
        about: "Kinds of damage players don't take, such as fall damage or damage from their own TNT.",
        fields: &[],
        text: None,
        children: &["damage"],
        template: "<disabledamage>\n<damage>fall</damage>\n</disabledamage>",
    },
    ModuleSpec {
        tag: "world-borders",
        label: "World borders",
        group: Group::World,
        about: "The playable area. A border can shrink to a new size after a while to force a fight.",
        fields: &[],
        text: None,
        children: &["world-border"],
        template: "<world-borders>\n</world-borders>",
    },
    ModuleSpec {
        tag: "kill-rewards",
        label: "Kill rewards",
        group: Group::Items,
        about: "Items or kits given for a kill.",
        fields: &[],
        text: None,
        children: &["kill-reward"],
        template: "<kill-rewards>\n</kill-rewards>",
    },
    ModuleSpec {
        tag: "itemkeep",
        label: "Items kept on death",
        group: Group::Items,
        about: "Items that stay in a player's inventory when they die.",
        fields: &[],
        text: None,
        children: &["item"],
        template: "<itemkeep>\n</itemkeep>",
    },
    ModuleSpec {
        tag: "itemremove",
        label: "Items not dropped",
        group: Group::Items,
        about: "Items that vanish instead of dropping when a player dies.",
        fields: &[],
        text: None,
        children: &["item"],
        template: "<itemremove>\n</itemremove>",
    },
    ModuleSpec {
        tag: "toolrepair",
        label: "Tool repair",
        group: Group::Items,
        about: "Picking up a tool you already have repairs it instead.",
        fields: &[],
        text: None,
        children: &["tool"],
        template: "<toolrepair>\n</toolrepair>",
    },
    ModuleSpec {
        tag: "spawners",
        label: "Item spawners",
        group: Group::Items,
        about: "Drop items or potions in an area on a timer.",
        fields: &[],
        text: None,
        children: &["spawner"],
        template: "<spawners>\n</spawners>",
    },
    ModuleSpec {
        tag: "renewables",
        label: "Renewable blocks",
        group: Group::World,
        about: "Blocks that grow back after they're broken.",
        fields: &[],
        text: None,
        children: &["renewable"],
        template: "<renewables>\n</renewables>",
    },
    ModuleSpec {
        tag: "timelock",
        label: "Time lock",
        group: Group::World,
        about: "Stop the day–night cycle.",
        fields: &[],
        text: Some(Choice(&["on", "off"])),
        children: &[],
        template: "<timelock>on</timelock>",
    },
    ModuleSpec {
        tag: "maxbuildheight",
        label: "Build height",
        group: Group::World,
        about: "Players can't place blocks at or above this Y.",
        fields: &[],
        text: Some(Number),
        children: &[],
        template: "<maxbuildheight>100</maxbuildheight>",
    },
    ModuleSpec {
        tag: "tnt",
        label: "TNT",
        group: Group::World,
        about: "How TNT behaves.",
        fields: &[],
        text: None,
        children: &["instantignite", "blockdamage", "yield", "power", "fuse"],
        template: "<tnt>\n    <instantignite>on</instantignite>\n</tnt>",
    },
    ModuleSpec {
        tag: "gamerules",
        label: "Game rules",
        group: Group::World,
        about: "Minecraft game rules, one element per rule, e.g. <doMobSpawning>false</doMobSpawning>.",
        fields: &[],
        text: None,
        children: &["doDaylightCycle", "doMobSpawning", "naturalRegeneration"],
        template: "<gamerules>\n</gamerules>",
    },
    ModuleSpec {
        tag: "broadcasts",
        label: "Broadcasts",
        group: Group::Rules,
        about: "Messages shown during the match.",
        fields: &[],
        text: None,
        children: &["tip", "alert"],
        template: "<broadcasts>\n</broadcasts>",
    },
    ModuleSpec {
        tag: "portals",
        label: "Portals",
        group: Group::World,
        about: "Teleport players who enter a region.",
        fields: &[],
        text: None,
        children: &["portal"],
        template: "<portals>\n</portals>",
    },
    ModuleSpec {
        tag: "constants",
        label: "Constants",
        group: Group::World,
        about: "Values used elsewhere as ${id}.",
        fields: &[],
        text: None,
        children: &["constant"],
        template: "<constants>\n</constants>",
    },
];

static ELEMENTS: &[ElementSpec] = &[
    // --- Spawns ---
    ElementSpec {
        name: "spawn",
        parent: None,
        label: "Team spawn",
        fields: &[
            f("team", Ref(T), "Who spawns here"),
            f("kit", Ref(K), "Kit given on spawn"),
            f("region", Ref(R), "Where players appear"),
            f("yaw", Number, "Facing: 0 south, 90 west, 180 north, -90 east"),
            f("pitch", Number, "Looking up (negative) or down (positive)"),
            f("sequential", Bool, "Use the regions in order instead of at random"),
            f("spread", Bool, "Spread players out over the region"),
            f("exclusive", Bool, "One player per spawn point"),
            f("filter", Ref(F), "Only players matching this spawn here"),
        ],
        text: None,
        children: &[],
        template: "<spawn team=\"{team}\" region=\"\" yaw=\"0\"/>",
    },
    ElementSpec {
        name: "default",
        parent: Some("spawns"),
        label: "Observer spawn",
        fields: &[f("region", Ref(R), "Where observers appear"), f("kit", Ref(K), "Kit for observers"), f("yaw", Number, "Facing")],
        text: None,
        children: &[],
        template: "<default region=\"\" yaw=\"0\"/>",
    },
    // --- Kits ---
    ElementSpec {
        name: "kit",
        parent: None,
        label: "Kit",
        fields: &[
            f("id", Text, "Name used to apply the kit"),
            f("parents", Refs(K), "Kits this one builds on, comma-separated"),
            f("force", Bool, "Replace items already in those slots"),
            f("potion-particles", Bool, "Show particles from the kit's effects"),
            f("discard-potion-bottles", Bool, "Remove empty bottles after drinking"),
            f("filter", Ref(F), "Only given to players matching this"),
        ],
        text: None,
        children: &["item", "helmet", "chestplate", "leggings", "boots", "effect", "clear", "health", "saturation", "foodlevel", "walk-speed", "fly"],
        template: "<kit id=\"{id}\">\n</kit>",
    },
    ElementSpec {
        name: "item",
        parent: Some("kit"),
        label: "Item",
        fields: &[
            f("slot", Number, "Hotbar 0–8, inventory 9–35"),
            f("material", Material, "e.g. iron sword"),
            f("amount", Number, "Stack size"),
            f("damage", Number, "Data value or durability used"),
            f("name", Text, "Custom display name"),
            f("lore", Text, "Lines separated by |"),
            f("unbreakable", Bool, "Never wears out"),
            f("enchantment", Text, "e.g. sharpness:2;knockback"),
            f("team-color", Bool, "Use the team's colour (wool, glass, clay…)"),
        ],
        text: None,
        children: &[],
        template: "<item slot=\"0\" material=\"stone sword\" unbreakable=\"true\"/>",
    },
    ElementSpec { name: "helmet", parent: None, label: "Helmet", fields: ARMOR, text: None, children: &[], template: "<helmet material=\"leather helmet\" team-color=\"true\" unbreakable=\"true\"/>" },
    ElementSpec { name: "chestplate", parent: None, label: "Chestplate", fields: ARMOR, text: None, children: &[], template: "<chestplate material=\"leather chestplate\" team-color=\"true\" unbreakable=\"true\"/>" },
    ElementSpec { name: "leggings", parent: None, label: "Leggings", fields: ARMOR, text: None, children: &[], template: "<leggings material=\"leather leggings\" team-color=\"true\" unbreakable=\"true\"/>" },
    ElementSpec { name: "boots", parent: None, label: "Boots", fields: ARMOR, text: None, children: &[], template: "<boots material=\"leather boots\" team-color=\"true\" unbreakable=\"true\"/>" },
    ElementSpec {
        name: "effect",
        parent: Some("kit"),
        label: "Potion effect",
        fields: &[f("duration", Duration, "How long; oo for forever"), f("amplifier", Number, "Level: 1 is level I")],
        text: Some(Text),
        children: &[],
        template: "<effect duration=\"oo\" amplifier=\"1\">speed</effect>",
    },
    ElementSpec { name: "clear", parent: Some("kit"), label: "Clear inventory first", fields: &[], text: None, children: &[], template: "<clear/>" },
    ElementSpec { name: "health", parent: Some("kit"), label: "Health", fields: &[], text: Some(Number), children: &[], template: "<health>20</health>" },
    ElementSpec { name: "saturation", parent: Some("kit"), label: "Saturation", fields: &[], text: Some(Number), children: &[], template: "<saturation>20</saturation>" },
    ElementSpec { name: "foodlevel", parent: Some("kit"), label: "Food level", fields: &[], text: Some(Number), children: &[], template: "<foodlevel>20</foodlevel>" },
    ElementSpec { name: "walk-speed", parent: Some("kit"), label: "Walk speed", fields: &[], text: Some(Number), children: &[], template: "<walk-speed>0.2</walk-speed>" },
    ElementSpec {
        name: "fly",
        parent: Some("kit"),
        label: "Flight",
        fields: &[f("can-fly", Bool, "Allowed to fly"), f("flying", Bool, "Start flying"), f("fly-speed", Number, "Speed multiplier")],
        text: None,
        children: &[],
        template: "<fly can-fly=\"true\"/>",
    },
    ElementSpec {
        name: "class",
        parent: Some("classes"),
        label: "Class",
        fields: &[
            f("name", Text, "Shown in /class"),
            f("description", Text, "One line about the class"),
            f("default", Bool, "Picked when a player hasn't chosen"),
            f("sticky", Bool, "Can't be changed mid-match"),
        ],
        text: None,
        children: &["kit"],
        template: "<class name=\"New class\">\n</class>",
    },
    // --- Objectives ---
    ElementSpec {
        name: "wool",
        parent: None,
        label: "Wool",
        fields: &[
            f("team", Ref(T), "The team that captures it"),
            f("color", DyeColor, "Wool colour"),
            f("monument", Ref(R), "Where it is placed"),
            f("location", Vector, "Where the wool starts (for tracking)"),
            f("craftable", Bool, "Players may craft this colour"),
            f("required", Bool, "Must be captured to win"),
            f("show", Bool, "Shown on the scoreboard"),
        ],
        text: None,
        children: &[],
        template: "<wool team=\"{team}\" color=\"white\" monument=\"\" location=\"0.5,64,0.5\"/>",
    },
    ElementSpec {
        name: "destroyable",
        parent: None,
        label: "Monument",
        fields: &[
            f("id", Text, "Optional id"),
            f("name", Text, "Shown on the scoreboard"),
            f("owner", Ref(T), "The team defending it"),
            f("materials", Text, "Blocks that count, e.g. obsidian;gold block"),
            f("region", Ref(R), "Where those blocks are"),
            f("completion", Text, "Share to break, e.g. 100% or 50%"),
            f("mode-changes", Bool, "Blocks change material over time"),
            f("show-progress", Bool, "Show percentage broken"),
            f("repairable", Bool, "Defenders can place blocks back"),
            f("sparks", Bool, "Firework sparks on break"),
            OBJECTIVE_COMMON[0],
            OBJECTIVE_COMMON[1],
        ],
        text: None,
        children: &[],
        template: "<destroyable name=\"Monument\" owner=\"{team}\" materials=\"obsidian\" region=\"\"/>",
    },
    ElementSpec {
        name: "core",
        parent: None,
        label: "Core",
        fields: &[
            f("id", Text, "Optional id"),
            f("name", Text, "Shown on the scoreboard"),
            f("team", Ref(T), "The team defending it"),
            f("material", Material, "The core's casing block"),
            f("region", Ref(R), "The core's area"),
            f("leak", Number, "Blocks the lava must fall to leak"),
            f("mode-changes", Bool, "Casing changes material over time"),
            OBJECTIVE_COMMON[0],
            OBJECTIVE_COMMON[1],
        ],
        text: None,
        children: &[],
        template: "<core team=\"{team}\" material=\"obsidian\" region=\"\"/>",
    },
    ElementSpec {
        name: "flag",
        parent: None,
        label: "Flag",
        fields: &[
            f("id", Text, "Id used by nets and filters"),
            f("name", Text, "Shown on the scoreboard"),
            f("color", DyeColor, "Banner colour"),
            f("owner", Ref(T), "The team defending it"),
            f("points", Number, "Points per capture"),
            f("pickup-filter", Ref(F), "Who can pick it up"),
            f("capture-filter", Ref(F), "Who can capture it"),
            f("recover-time", Duration, "Time before a dropped flag returns"),
            f("shared", Bool, "Several teams can capture it"),
            OBJECTIVE_COMMON[0],
            OBJECTIVE_COMMON[1],
        ],
        text: None,
        children: &["post", "net"],
        template: "<flag id=\"{id}\" color=\"white\" owner=\"{team}\">\n</flag>",
    },
    ElementSpec {
        name: "post",
        parent: None,
        label: "Flag post",
        fields: &[f("region", Ref(R), "Where the flag stands"), f("owner", Ref(T), "Team owning the post"), f("yaw", Number, "Banner facing"), f("respawn-time", Duration, "Time before the flag returns")],
        text: None,
        children: &[],
        template: "<post region=\"\"/>",
    },
    ElementSpec {
        name: "net",
        parent: None,
        label: "Capture net",
        fields: &[f("region", Ref(R), "Where the flag is captured"), f("owner", Ref(T), "Team that captures here"), f("points", Number, "Points per capture"), f("capture-filter", Ref(F), "Who can capture here")],
        text: None,
        children: &[],
        template: "<net region=\"\" owner=\"{team}\"/>",
    },
    ElementSpec {
        name: "control-point",
        parent: None,
        label: "Control point",
        fields: CONTROL_POINT,
        text: None,
        children: &[],
        template: "<control-point id=\"{id}\" name=\"Point\" capture=\"\" capture-time=\"10s\"/>",
    },
    ElementSpec { name: "hill", parent: None, label: "Hill", fields: CONTROL_POINT, text: None, children: &[], template: "<hill id=\"{id}\" name=\"Hill\" capture=\"\" capture-time=\"10s\" points=\"1\"/>" },
    // --- Score, blitz, broadcasts ---
    ElementSpec { name: "limit", parent: Some("score"), label: "Score to win", fields: &[], text: Some(Number), children: &[], template: "<limit>50</limit>" },
    ElementSpec { name: "kills", parent: Some("score"), label: "Points per kill", fields: &[], text: Some(Number), children: &[], template: "<kills>1</kills>" },
    ElementSpec { name: "deaths", parent: Some("score"), label: "Points per death", fields: &[], text: Some(Number), children: &[], template: "<deaths>-1</deaths>" },
    ElementSpec { name: "mercy", parent: Some("score"), label: "Mercy rule lead", fields: &[], text: Some(Number), children: &[], template: "<mercy>25</mercy>" },
    ElementSpec {
        name: "box",
        parent: Some("score"),
        label: "Scorebox",
        fields: &[f("region", Ref(R), "Enter to score"), f("points", Number, "Points per entry"), f("filter", Ref(F), "Who can score here")],
        text: None,
        children: &[],
        template: "<box region=\"\" points=\"1\"/>",
    },
    ElementSpec { name: "lives", parent: Some("blitz"), label: "Lives", fields: &[], text: Some(Number), children: &[], template: "<lives>1</lives>" },
    ElementSpec {
        name: "tip",
        parent: Some("broadcasts"),
        label: "Tip",
        fields: BROADCAST,
        text: Some(Text),
        children: &[],
        template: "<tip after=\"1m\">Message</tip>",
    },
    ElementSpec { name: "alert", parent: Some("broadcasts"), label: "Alert", fields: BROADCAST, text: Some(Text), children: &[], template: "<alert after=\"1m\">Message</alert>" },
    // --- Filters ---
    ElementSpec { name: "team", parent: Some("filters|all|any|not|one"), label: "Team filter", fields: &[f("id", Text, "Filter id")], text: Some(Ref(T)), children: &[], template: "<team id=\"{id}\">{team}</team>" },
    ElementSpec { name: "all", parent: None, label: "All of", fields: &[f("id", Text, "Filter id")], text: None, children: &["team", "not", "material", "void"], template: "<all id=\"{id}\">\n</all>" },
    ElementSpec { name: "any", parent: None, label: "Any of", fields: &[f("id", Text, "Filter id")], text: None, children: &["team", "not", "material", "void"], template: "<any id=\"{id}\">\n</any>" },
    ElementSpec { name: "not", parent: None, label: "Not", fields: &[f("id", Text, "Filter id")], text: None, children: &["team", "material", "void"], template: "<not id=\"{id}\">\n</not>" },
    ElementSpec { name: "material", parent: None, label: "Material filter", fields: &[f("id", Text, "Filter id")], text: Some(Material), children: &[], template: "<material id=\"{id}\">stone</material>" },
    ElementSpec { name: "void", parent: None, label: "Above the void", fields: &[f("id", Text, "Filter id")], text: None, children: &[], template: "<void id=\"{id}\"/>" },
    ElementSpec { name: "carrying", parent: None, label: "Carrying an item", fields: &[f("id", Text, "Filter id")], text: None, children: &[], template: "<carrying id=\"{id}\" material=\"stone\"/>" },
    // --- Regions ---
    ElementSpec {
        name: "apply",
        parent: None,
        label: "Region rule",
        fields: &[
            f("region", Ref(R), "Where the rule applies"),
            f("enter", Ref(F), "Who may enter"),
            f("leave", Ref(F), "Who may leave"),
            f("block", Ref(F), "Who may place and break blocks"),
            f("block-place", Ref(F), "Who may place blocks"),
            f("block-break", Ref(F), "Who may break blocks"),
            f("use", Ref(F), "Who may use blocks (chests, doors…)"),
            f("kit", Ref(K), "Kit given on entering"),
            f("lend-kit", Ref(K), "Kit given on entering and taken on leaving"),
            f("velocity", Vector, "Push players entering"),
            f("message", Text, "Shown when a rule stops a player"),
            f("filter", Ref(F), "Only applies to players matching this"),
        ],
        text: None,
        children: &[],
        template: "<apply region=\"\" enter=\"\" message=\"You may not enter this area\"/>",
    },
    ElementSpec {
        name: "cuboid",
        parent: None,
        label: "Cuboid",
        fields: &[f("id", Text, "Region id"), f("min", Vector, "Lowest corner"), f("max", Vector, "Highest corner")],
        text: None,
        children: &[],
        template: "<cuboid id=\"{id}\" min=\"0,0,0\" max=\"1,1,1\"/>",
    },
    ElementSpec {
        name: "rectangle",
        parent: None,
        label: "Rectangle",
        fields: &[f("id", Text, "Region id"), f("min", Text, "One corner as x,z"), f("max", Text, "The opposite corner as x,z")],
        text: None,
        children: &[],
        template: "<rectangle id=\"{id}\" min=\"0,0\" max=\"1,1\"/>",
    },
    ElementSpec {
        name: "circle",
        parent: None,
        label: "Circle",
        fields: &[f("id", Text, "Region id"), f("center", Text, "Centre as x,z"), f("radius", Number, "Radius in blocks")],
        text: None,
        children: &[],
        template: "<circle id=\"{id}\" center=\"0,0\" radius=\"5\"/>",
    },
    ElementSpec {
        name: "cylinder",
        parent: None,
        label: "Cylinder",
        fields: &[f("id", Text, "Region id"), f("base", Vector, "Centre of the bottom face"), f("radius", Number, "Radius in blocks"), f("height", Number, "Height in blocks")],
        text: None,
        children: &[],
        template: "<cylinder id=\"{id}\" base=\"0.5,64,0.5\" radius=\"3\" height=\"3\"/>",
    },
    ElementSpec {
        name: "sphere",
        parent: None,
        label: "Sphere",
        fields: &[f("id", Text, "Region id"), f("origin", Vector, "Centre"), f("radius", Number, "Radius in blocks")],
        text: None,
        children: &[],
        template: "<sphere id=\"{id}\" origin=\"0.5,64,0.5\" radius=\"3\"/>",
    },
    ElementSpec { name: "block", parent: None, label: "Block", fields: &[f("id", Text, "Region id")], text: Some(Vector), children: &[], template: "<block id=\"{id}\">0,64,0</block>" },
    ElementSpec {
        name: "point",
        parent: None,
        label: "Point",
        fields: &[f("id", Text, "Region id"), f("yaw", Number, "Facing, -180 to 180"), f("pitch", Number, "Looking up or down, -90 to 90")],
        text: Some(Vector),
        children: &[],
        template: "<point id=\"{id}\">0.5,64,0.5</point>",
    },
    ElementSpec {
        name: "region",
        parent: Some("union|intersect|complement|negative"),
        label: "Region",
        fields: &[f("id", Ref(R), "A region defined elsewhere")],
        text: None,
        children: &[],
        template: "<region id=\"\"/>",
    },
    ElementSpec { name: "union", parent: None, label: "Union", fields: &[f("id", Text, "Region id")], text: None, children: &["region", "cuboid", "rectangle", "cylinder", "circle", "sphere", "block"], template: "<union id=\"{id}\">\n</union>" },
    ElementSpec { name: "intersect", parent: None, label: "Overlap of", fields: &[f("id", Text, "Region id")], text: None, children: &["region", "cuboid", "rectangle", "cylinder", "circle", "sphere", "block"], template: "<intersect id=\"{id}\">\n</intersect>" },
    ElementSpec { name: "complement", parent: None, label: "First minus the rest", fields: &[f("id", Text, "Region id")], text: None, children: &["region", "cuboid", "rectangle", "cylinder", "circle", "sphere", "block"], template: "<complement id=\"{id}\">\n</complement>" },
    ElementSpec { name: "negative", parent: None, label: "Everywhere except", fields: &[f("id", Text, "Region id")], text: None, children: &["region", "cuboid", "rectangle", "cylinder", "circle", "sphere", "block"], template: "<negative id=\"{id}\">\n</negative>" },
    // --- Items ---
    ElementSpec {
        name: "kill-reward",
        parent: None,
        label: "Kill reward",
        fields: &[f("kit", Ref(K), "Kit given for the kill"), f("filter", Ref(F), "Which kills count")],
        text: None,
        children: &["item"],
        template: "<kill-reward>\n    <item material=\"golden apple\"/>\n</kill-reward>",
    },
    ElementSpec { name: "item", parent: Some("itemkeep"), label: "Kept item", fields: &[], text: Some(Material), children: &[], template: "<item>iron sword</item>" },
    ElementSpec { name: "item", parent: Some("itemremove"), label: "Removed item", fields: &[], text: Some(Material), children: &[], template: "<item>leather helmet</item>" },
    ElementSpec { name: "item", parent: Some("kill-reward"), label: "Item", fields: &[f("material", Material, "e.g. golden apple"), f("amount", Number, "Stack size")], text: None, children: &[], template: "<item material=\"golden apple\"/>" },
    ElementSpec { name: "tool", parent: Some("toolrepair"), label: "Tool", fields: &[], text: Some(Material), children: &[], template: "<tool>iron sword</tool>" },
    ElementSpec {
        name: "spawner",
        parent: None,
        label: "Item spawner",
        fields: &[
            f("spawn-region", Ref(R), "Where items appear"),
            f("player-region", Ref(R), "Players must be here for it to run"),
            f("delay", Duration, "Time between drops"),
            f("max-entities", Number, "Stop when this many items are lying around"),
            f("filter", Ref(F), "Only runs while this matches"),
        ],
        text: None,
        children: &["item"],
        template: "<spawner spawn-region=\"\" player-region=\"\" delay=\"10s\">\n    <item material=\"arrow\" amount=\"8\"/>\n</spawner>",
    },
    ElementSpec { name: "item", parent: Some("spawner"), label: "Item", fields: &[f("material", Material, "e.g. arrow"), f("amount", Number, "Stack size")], text: None, children: &[], template: "<item material=\"arrow\" amount=\"8\"/>" },
    // --- World ---
    ElementSpec {
        name: "renewable",
        parent: None,
        label: "Renewable",
        fields: &[
            f("region", Ref(R), "Where blocks grow back"),
            f("renew-filter", Ref(F), "Which blocks grow back"),
            f("replace-filter", Ref(F), "Which blocks they may replace"),
            f("rate", Number, "Blocks per second"),
            f("grow", Bool, "Only grow next to existing blocks"),
            f("avoid-players", Number, "Don't grow within this many blocks of a player"),
        ],
        text: None,
        children: &[],
        template: "<renewable region=\"\" rate=\"1\"/>",
    },
    ElementSpec {
        name: "portal",
        parent: None,
        label: "Portal",
        fields: &[f("region", Ref(R), "Step in here"), f("destination", Ref(R), "Arrive here"), f("filter", Ref(F), "Who can use it"), f("sound", Bool, "Play a sound")],
        text: None,
        children: &[],
        template: "<portal region=\"\" destination=\"\"/>",
    },
    ElementSpec { name: "instantignite", parent: Some("tnt"), label: "Light when placed", fields: &[], text: Some(Choice(&["on", "off"])), children: &[], template: "<instantignite>on</instantignite>" },
    ElementSpec { name: "blockdamage", parent: Some("tnt"), label: "Breaks blocks", fields: &[], text: Some(Choice(&["on", "off"])), children: &[], template: "<blockdamage>on</blockdamage>" },
    ElementSpec { name: "yield", parent: Some("tnt"), label: "Share of blocks dropped", fields: &[], text: Some(Number), children: &[], template: "<yield>0.3</yield>" },
    ElementSpec { name: "power", parent: Some("tnt"), label: "Explosion power", fields: &[], text: Some(Number), children: &[], template: "<power>4</power>" },
    ElementSpec { name: "fuse", parent: Some("tnt"), label: "Fuse", fields: &[], text: Some(Duration), children: &[], template: "<fuse>4s</fuse>" },
    ElementSpec { name: "doDaylightCycle", parent: Some("gamerules"), label: "doDaylightCycle", fields: &[], text: Some(Choice(&["true", "false"])), children: &[], template: "<doDaylightCycle>false</doDaylightCycle>" },
    ElementSpec { name: "doMobSpawning", parent: Some("gamerules"), label: "doMobSpawning", fields: &[], text: Some(Choice(&["true", "false"])), children: &[], template: "<doMobSpawning>false</doMobSpawning>" },
    ElementSpec { name: "naturalRegeneration", parent: Some("gamerules"), label: "naturalRegeneration", fields: &[], text: Some(Choice(&["true", "false"])), children: &[], template: "<naturalRegeneration>false</naturalRegeneration>" },
    ElementSpec { name: "rule", parent: Some("item-mods"), label: "Rule", fields: &[], text: None, children: &["match", "modify"], template: "<rule>\n<match>\n<material>iron sword</material>\n</match>\n<modify unbreakable=\"true\"/>\n</rule>" },
    ElementSpec { name: "match", parent: Some("rule"), label: "Matches", fields: &[], text: None, children: &["material"], template: "<match>\n</match>" },
    ElementSpec { name: "material", parent: Some("match"), label: "Material", fields: &[], text: Some(Material), children: &[], template: "<material>iron sword</material>" },
    ElementSpec {
        name: "modify",
        parent: Some("rule"),
        label: "Changes",
        fields: &[
            f("unbreakable", Bool, "Never wears out"),
            f("enchantment", Text, "Adds enchantments, e.g. sharpness:1"),
            f("name", Text, "Display name"),
            f("lore", Text, "Description lines, separated by |"),
            f("team-color", Bool, "Dye leather in the holder's team colour"),
            f("prevent-sharing", Bool, "Can't be given to other players"),
            f("hide-flags", Number, "Hide tooltip lines (a bit mask, 63 hides all)"),
        ],
        text: None,
        children: &[],
        template: "<modify unbreakable=\"true\"/>",
    },
    ElementSpec { name: "depletion", parent: Some("hunger"), label: "Food goes down", fields: &[], text: Some(Choice(&["on", "off"])), children: &[], template: "<depletion>off</depletion>" },
    ElementSpec {
        name: "damage",
        parent: Some("disabledamage"),
        label: "Damage",
        fields: &[f("ancestor", Choice(&["self", "ally", "enemy", "other"]), "Only when caused by this player")],
        text: Some(Choice(&["fall", "block explosion", "entity explosion", "lava", "fire", "fire tick", "drowning", "suffocation", "lightning", "void", "poison", "magic", "starvation", "contact"])),
        children: &[],
        template: "<damage>fall</damage>",
    },
    ElementSpec {
        name: "world-border",
        parent: Some("world-borders"),
        label: "Border",
        fields: &[
            f("center", Text, "Centre as x,z"),
            f("size", Number, "Width in blocks"),
            f("after", Duration, "When this size applies"),
            f("duration", Duration, "Time to shrink to it"),
            f("damage", Number, "Damage per second outside"),
            f("buffer", Number, "Blocks outside before damage starts"),
            f("warning-distance", Number, "Warn players this close"),
            f("when", Ref(F), "Apply when this filter passes"),
        ],
        text: None,
        children: &[],
        template: "<world-border center=\"0,0\" size=\"200\"/>",
    },
    ElementSpec { name: "constant", parent: Some("constants"), label: "Constant", fields: &[f("id", Text, "Used as ${id}")], text: Some(Text), children: &[], template: "<constant id=\"{id}\">0</constant>" },
];

const CONTROL_POINT: &[Field] = &[
    f("id", Text, "Id used by filters"),
    f("name", Text, "Shown on the scoreboard"),
    f("capture", Ref(R), "Stand here to capture"),
    f("progress", Ref(R), "Blocks that show capture progress"),
    f("capture-time", Duration, "Time to capture alone"),
    f("capture-rule", Choice(&["exclusive", "majority", "lead"]), "How contested captures work"),
    f("time-multiplier", Number, "Faster capture per extra player"),
    f("incremental", Bool, "Progress is kept when players leave"),
    f("neutral-state", Bool, "Must be neutralised before capturing"),
    f("permanent", Bool, "Can't be taken back once captured"),
    f("owner", Ref(T), "Team that owns it at the start"),
    f("points", Number, "Points while held"),
    f("capture-filter", Ref(F), "Who can capture"),
    f("required", Bool, "Must be held to win"),
    f("show", Bool, "Shown on the scoreboard"),
];

const BROADCAST: &[Field] = &[
    f("after", Duration, "Time into the match"),
    f("every", Duration, "Repeat interval"),
    f("count", Number, "How many times to repeat"),
    f("filter", Ref(F), "Who sees it"),
];

/// Elements that belong under Map info rather than a module section.
pub const HEADER_TAGS: &[&str] = &["name", "version", "objective", "gamemode", "created", "authors", "contributors", "phase", "game"];

pub fn modules() -> &'static [ModuleSpec] {
    MODULES
}

pub fn module(tag: &str) -> Option<&'static ModuleSpec> {
    MODULES.iter().find(|m| m.tag == tag)
}

/// The spec for `name` inside `parent`, preferring one written for that parent.
pub fn element(parent: Option<&str>, name: &str) -> Option<&'static ElementSpec> {
    ELEMENTS
        .iter()
        .find(|e| e.name == name && e.parent.zip(parent).is_some_and(|(list, p)| list.split('|').any(|x| x == p)))
        .or_else(|| ELEMENTS.iter().find(|e| e.name == name && e.parent.is_none()))
}

/// A field of `name` (in `parent`), or of the module `name` itself.
pub fn field(parent: Option<&str>, name: &str, attr: &str) -> Option<&'static Field> {
    element(parent, name)
        .map(|e| e.fields)
        .or_else(|| module(name).map(|m| m.fields))
        .and_then(|fields| fields.iter().find(|f| f.name == attr))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    #[test]
    fn templates_parse() {
        for m in modules() {
            let doc = Document::parse(m.template);
            assert!(!doc.has_errors(), "module {}: {}", m.tag, m.template);
            for c in m.children {
                assert!(element(Some(m.tag), c).is_some(), "module {} lists child {c} with no spec", m.tag);
            }
        }
        for e in ELEMENTS {
            let xml = e.template.replace("{id}", "x").replace("{team}", "red");
            assert!(!Document::parse(&xml).has_errors(), "element {}: {xml}", e.name);
            for c in e.children {
                assert!(element(Some(e.name), c).is_some(), "element {} lists child {c} with no spec", e.name);
            }
        }
    }

    #[test]
    fn lookup_prefers_the_parent() {
        assert_eq!(element(Some("itemkeep"), "item").unwrap().text, Some(Kind::Material));
        assert_eq!(element(Some("kit"), "item").unwrap().label, "Item");
        assert_eq!(element(Some("wools"), "wool").unwrap().label, "Wool");
        assert_eq!(field(Some("wools"), "wool", "monument").unwrap().kind, Kind::Ref(Namespace::Region));
    }
}
