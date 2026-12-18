"""Writes templates/<gamemode>.xml: one starter map.xml per PGM gamemode.

Module shapes follow the published maps in OvercastCommunity/CommunityMaps.
Coordinates are placeholders around 0,64,0: the app replaces them as
regions are drawn. Run: python3 tools/gen_templates.py
"""
import os

PROTO = "1.5.1"
OUT = os.path.join(os.path.dirname(__file__), "..", "templates")

TEAMS2 = [("red-team", "dark red", "Red", -50), ("blue-team", "blue", "Blue", 50)]
TEAMS4 = [("red-team", "dark red", "Red", (-50, 0)), ("blue-team", "blue", "Blue", (50, 0)),
          ("green-team", "dark green", "Green", (0, -50)), ("yellow-team", "yellow", "Yellow", (0, 50))]


def short(team_id):
    return team_id.removesuffix("-team")


def header(gm, title, objective, comment):
    return f'''<?xml version="1.0"?>
<!-- {comment} -->
<map proto="{PROTO}">
<name>{title}</name>
<version>1.0.0</version>
<objective>{objective}</objective>
<gamemode>{gm}</gamemode>
<authors>
    <author uuid="00000000-0000-0000-0000-000000000000"/>
</authors>
'''


def teams_xml(teams, max_=12):
    rows = "".join(f'    <team id="{i}" color="{c}" max="{max_}" max-overfill="{max_ + max_ // 3}">{n}</team>\n' for i, c, n, _ in teams)
    return f"<teams>\n{rows}</teams>\n"


def kit(items, extra=""):
    rows = "".join(f"        {i}\n" for i in items)
    return f'''<kits>
    <kit id="spawn-kit">
        <clear/>
{rows}        <helmet unbreakable="true" team-color="true" material="leather helmet"/>
        <chestplate unbreakable="true" team-color="true" material="leather chestplate"/>
        <leggings unbreakable="true" team-color="true" material="leather leggings"/>
        <boots unbreakable="true" team-color="true" material="leather boots"/>
    </kit>
{extra}</kits>
'''


PVP_ITEMS = [
    '<item slot="0" unbreakable="true" material="stone sword"/>',
    '<item slot="1" unbreakable="true" material="bow"/>',
    '<item slot="2" unbreakable="true" material="iron pickaxe"/>',
    '<item slot="3" unbreakable="true" material="iron axe"/>',
    '<item slot="4" amount="64" material="wood"/>',
    '<item slot="5" amount="32" material="stained glass" team-color="true"/>',
    '<item slot="6" material="golden apple"/>',
    '<item slot="28" amount="32" material="arrow"/>',
]
FIGHT_ITEMS = [
    '<item slot="0" unbreakable="true" material="iron sword"/>',
    '<item slot="1" unbreakable="true" material="bow"/>',
    '<item slot="2" material="golden apple"/>',
    '<item slot="28" amount="32" material="arrow"/>',
]


def pos(p):
    return p if isinstance(p, tuple) else (p, 0)


def spawns_xml(teams, kit_id="spawn-kit"):
    rows = ""
    for i, _, _, p in teams:
        x, z = pos(p)
        yaw = {(-1, 0): -90, (1, 0): 90, (0, -1): 0, (0, 1): 180}.get(((x > 0) - (x < 0), (z > 0) - (z < 0)), 0)
        rows += f'''    <spawn team="{i}" kit="{kit_id}" yaw="{yaw}">
        <regions>
            <point>{x}.5,64,{z}.5</point>
        </regions>
    </spawn>
'''
    return f'''<spawns>
{rows}    <default yaw="0">
        <regions>
            <point>0.5,80,0.5</point>
        </regions>
    </default>
</spawns>
'''


def team_filters(teams, extra=""):
    rows = "".join(f'    <team id="only-{short(i)}">{i}</team>\n' for i, *_ in teams)
    return f"<filters>\n{rows}{extra}</filters>\n"


def cuboid(id_, x, z, r=5, y0=60, y1=72):
    return f'<cuboid id="{id_}" min="{x - r},{y0},{z - r}" max="{x + r + 1},{y1},{z + r + 1}"/>'


def regions_xml(teams, extra="", protect=True):
    spawn_regions = "".join(f"        {cuboid(short(i) + '-spawn', *pos(p))}\n" for i, *_, p in teams)
    applies = ""
    if protect:
        applies = "".join(f'    <apply enter="only-{short(i)}" region="{short(i)}-spawn" message="You may not enter the enemy spawn!"/>\n' for i, *_ in teams)
        applies += '    <apply block="never" region="spawns" message="You may not modify spawns!"/>\n'
    return f'''<regions>
    <union id="spawns">
{spawn_regions}    </union>
{extra}{applies}</regions>
'''


BASICS = '''<hunger>
    <depletion>off</depletion>
</hunger>
<itemremove>
    <item>leather helmet</item>
    <item>leather chestplate</item>
    <item>leather leggings</item>
    <item>leather boots</item>
    <item>golden apple</item>
    <item>arrow</item>
</itemremove>
<toolrepair>
    <tool>stone sword</tool>
    <tool>bow</tool>
    <tool>iron pickaxe</tool>
    <tool>iron axe</tool>
</toolrepair>
'''
FIGHT_BASICS = '''<hunger>
    <depletion>off</depletion>
</hunger>
<itemremove>
    <item>leather helmet</item>
    <item>leather chestplate</item>
    <item>leather leggings</item>
    <item>leather boots</item>
</itemremove>
'''


def team_map(gm, title, objective, comment, modules, teams=TEAMS2, items=PVP_ITEMS, basics=BASICS,
             region_extra="", filter_extra="", kits_extra="", protect=True, max_=12):
    return (header(gm, title, objective, comment) + teams_xml(teams, max_) + kit(items, kits_extra)
            + spawns_xml(teams) + team_filters(teams, filter_extra) + regions_xml(teams, region_extra, protect)
            + modules + basics + "</map>\n")


def ffa_map(gm, title, objective, comment, modules, items=FIGHT_ITEMS, max_=24):
    return header(gm, title, objective, comment) + f'''<players max="{max_}" colors="true"/>
{kit(items).replace(' team-color="true"', '')}<spawns>
    <spawn kit="spawn-kit" spread="true" safe="true">
        <regions>
            <cylinder id="player-spawn" base="0.5,64,0.5" radius="20" height="1"/>
        </regions>
    </spawn>
    <default yaw="0">
        <regions>
            <point>0.5,80,0.5</point>
        </regions>
    </default>
</spawns>
{modules}{FIGHT_BASICS}</map>
'''


T = {}

# --- Objective modes -------------------------------------------------------
wools = "".join(f'''    <wool team="{i}" color="{w}" location="{-pos(p)[0] * 1.6:.0f}.5,64,0.5">
        <monument>
            <block>{pos(p)[0] // 2},64,10</block>
        </monument>
    </wool>
''' for (i, _, _, p), w in zip(TEAMS2, ["lime", "orange"]))
wool_rooms = "".join(f'    {cuboid(n + "-wool-room", -pos(p)[0] * 8 // 5, 0, 6)}\n' for (i, _, _, p), n in zip(TEAMS2, ["blue", "red"]))
T["ctw"] = team_map("ctw", "Untitled CTW Map", "Capture the enemy wool and place it on your monument.",
                    "Capture the Wool: each team takes a wool from the enemy wool room to its monument.",
                    f"<wools>\n{wools}</wools>\n<maxbuildheight>100</maxbuildheight>\n",
                    region_extra=wool_rooms + "".join(
                        f'    <apply enter="not-{n}" region="{n}-wool-room" message="You may not enter your own wool room!"/>\n' for n in ["red", "blue"]),
                    filter_extra="".join(f'    <not id="not-{short(i)}">\n        <team>{i}</team>\n    </not>\n' for i, *_ in TEAMS2))

T["rfw"] = team_map("rfw", "Untitled RFW Map", "Be the first team to bring your own wool home.",
                    "Race for Wool: each team races to capture its own wool. Nobody can enter the other team's path.",
                    "<wools>\n" + "".join(f'''    <wool team="{i}" color="{w}" location="{pos(p)[0] * 2}.5,64,40.5">
        <monument>
            <block>{pos(p)[0]},64,0</block>
        </monument>
    </wool>
''' for (i, _, _, p), w in zip(TEAMS2, ["red", "blue"])) + "</wools>\n")

destroyables = "".join(f'''    <destroyable id="{short(i)}-monument" name="{n} Monument" owner="{i}">
        <region>
            <cuboid min="{pos(p)[0] * 2},64,-2" max="{pos(p)[0] * 2 + 2},67,1"/>
        </region>
    </destroyable>
''' for i, _, n, p in TEAMS2)
T["dtm"] = team_map("dtm", "Untitled DTM Map", "Destroy the enemy monument.",
                    "Destroy the Monument: break most of the enemy monument's blocks.",
                    f'<destroyables materials="obsidian" completion="100%" repairable="false">\n{destroyables}</destroyables>\n')

T["dtc"] = team_map("dtc", "Untitled DTC Map", "Leak lava from the enemy core.",
                    "Destroy the Core: break into the enemy core until its lava leaks.",
                    '<cores material="obsidian" leak="5">\n' + "".join(
                        f'    <core team="{i}" region="{short(i)}-core" name="{n} Core"/>\n' for i, _, n, _ in TEAMS2) + "</cores>\n",
                    region_extra="".join(f'    <cuboid id="{short(i)}-core" min="{pos(p)[0] * 2 - 2},60,-2" max="{pos(p)[0] * 2 + 3},65,3"/>\n' for i, *_, p in TEAMS2))

T["mixed"] = team_map("mixed", "Untitled Mixed Map", "Capture the enemy wool and destroy the enemy monument.",
                      "Mixed: several objective types in one map, here wools and monuments.",
                      f"<wools>\n{wools}</wools>\n<destroyables materials=\"obsidian\" repairable=\"false\">\n{destroyables}</destroyables>\n")

T["ad"] = team_map("ad", "Untitled Attack/Defend Map", "Attackers: destroy the monuments before time runs out. Defenders: hold out.",
                   "Attack/Defend: one team attacks the objectives, the other defends them until time runs out.",
                   '<destroyables materials="obsidian" repairable="false">\n'
                   '    <destroyable id="monument-a" name="Monument A" owner="defenders">\n        <region>\n            <cuboid min="0,64,-20" max="2,67,-18"/>\n        </region>\n    </destroyable>\n'
                   '    <destroyable id="monument-b" name="Monument B" owner="defenders">\n        <region>\n            <cuboid min="0,64,18" max="2,67,20"/>\n        </region>\n    </destroyable>\n'
                   "</destroyables>\n<time>10m</time>\n",
                   teams=[("attackers", "red", "Attackers", -50), ("defenders", "blue", "Defenders", 50)])

flags = "".join(f'''    <flag id="{short(i)}-flag" name="{n} Flag" color="{c.split()[-1]}" owner="{i}">
        <post>{pos(p)[0] * 2}.5,64,0.5</post>
    </flag>
''' for i, c, n, p in TEAMS2)
nets = "".join(f'        <net region="{short(i)}-net" flag="{short(o)}-flag" capture-filter="only-{short(i)}"/>\n'
               for (i, *_), (o, *_) in [(TEAMS2[0], TEAMS2[1]), (TEAMS2[1], TEAMS2[0])])
T["ctf"] = team_map("ctf", "Untitled CTF Map", "Take the enemy flag back to your base.",
                    "Capture the Flag: carry the enemy flag into your net. First to the score limit wins.",
                    f'<flags>\n{flags}    <flags points="1">\n{nets}    </flags>\n</flags>\n<score>\n    <limit>3</limit>\n</score>\n<time>15m</time>\n',
                    region_extra="".join(f'    {cuboid(short(i) + "-net", pos(p)[0] * 2, 0, 2, 63, 67)}\n' for i, *_, p in TEAMS2))

T["kotf"] = team_map("kotf", "Untitled KotF Map", "Hold the enemy flag to earn points.",
                     "King of the Flag: carrying the enemy flag earns points over time.",
                     "<flags>\n" + "".join(f'''    <flag id="{short(i)}-flag" name="{n} Flag" color="{c.split()[-1]}" pickup-filter="only-{short(o)}" shared="false" points-rate="1">
        <post return-time="0s" respawn-time="10s">{pos(p)[0] // 2}.5,64,0.5</post>
    </flag>
''' for (i, c, n, p), (o, *_) in zip(TEAMS2, reversed(TEAMS2))) + "</flags>\n<score>\n    <limit>300</limit>\n    <kills>1</kills>\n</score>\n<time>15m</time>\n",
                     items=FIGHT_ITEMS, basics=FIGHT_BASICS)

T["ffb"] = team_map("ffb", "Untitled Flag Football Map", "Carry the ball into the enemy end zone.",
                    "Flag Football: one neutral flag; score by carrying it into the enemy end zone.",
                    '<flags>\n    <flag id="ball" name="Ball" color="white">\n        <post respawn-time="5s">0.5,64,0.5</post>\n    </flag>\n    <flags points="1">\n'
                    + "".join(f'        <net region="{short(o)}-end-zone" flag="ball" capture-filter="only-{short(i)}"/>\n' for (i, *_), (o, *_) in [(TEAMS2[0], TEAMS2[1]), (TEAMS2[1], TEAMS2[0])])
                    + "    </flags>\n</flags>\n<score>\n    <limit>5</limit>\n</score>\n<time>10m</time>\n",
                    region_extra="".join(f'    {cuboid(short(i) + "-end-zone", pos(p)[0], 0, 6, 63, 70)}\n' for i, *_, p in TEAMS2),
                    items=FIGHT_ITEMS, basics=FIGHT_BASICS, protect=False)

def hills(points, attrs, scored):
    rows = "".join(f'    <control-point id="{pid}" name="{name}" capture="{pid}-capture"{" points=\"1\"" if scored else ""}/>\n' for pid, name, _ in points)
    regs = "".join(f'    <cylinder id="{pid}-capture" base="{x}.5,64,0.5" radius="4" height="4"/>\n' for pid, _, x in points)
    return f"<control-points {attrs}>\n{rows}</control-points>\n", regs

mods, regs = hills([("hill", "Hill", 0)], 'capture-time="10s" neutral-state="true" permanent="false" incremental="true"', True)
T["koth"] = team_map("koth", "Untitled KotH Map", "Hold the hill to score points.",
                     "King of the Hill: owning a hill earns points every second.",
                     mods + "<score>\n    <limit>300</limit>\n</score>\n<time>15m</time>\n", region_extra=regs, items=FIGHT_ITEMS, basics=FIGHT_BASICS)
mods, regs = hills([("point", "Point", 0)], 'capture-time="15s" neutral-state="true" permanent="false"', True)
T["cp"] = team_map("cp", "Untitled CP Map", "Capture and hold the point.",
                   "Control the Point: capture the single point and hold it to score.",
                   mods + "<score>\n    <limit>200</limit>\n</score>\n<time>15m</time>\n", region_extra=regs, items=FIGHT_ITEMS, basics=FIGHT_BASICS)
mods, regs = hills([("red-last", "Red Last", -40), ("red-second", "Red Second", -20), ("middle", "Middle", 0),
                    ("blue-second", "Blue Second", 20), ("blue-last", "Blue Last", 40)],
                   'capture-time="15s" neutral-state="true" permanent="false" required="true"', False)
T["5cp"] = team_map("5cp", "Untitled 5CP Map", "Capture all five control points.",
                    "5 Control Points: push through the points in a line and own all five.",
                    mods + "<time>20m</time>\n", region_extra=regs, items=FIGHT_ITEMS, basics=FIGHT_BASICS)

T["payload"] = team_map("payload", "Untitled Payload Map", "Attackers: push the payload to the end of the track. Defenders: stop them.",
                        "Payload: attackers escort a minecart along a rail track; defenders hold it back.",
                        '<payloads capture-filter="only-attackers" radius="3.5" permanent="true" show-progress="true" neutral-state="true">\n'
                        '    <payload id="payload" location="0.5,64,-40.5" name="Payload">\n        <captured>\n            <cuboid min="-2,64,40" max="3,68,45"/>\n        </captured>\n    </payload>\n'
                        "</payloads>\n<time>10m</time>\n",
                        teams=[("attackers", "red", "Attackers", -50), ("defenders", "blue", "Defenders", 50)], items=FIGHT_ITEMS, basics=FIGHT_BASICS)

# --- Fighting modes --------------------------------------------------------
T["tdm"] = team_map("tdm", "Untitled TDM Map", "Kill the most enemies before time runs out.",
                    "Deathmatch: each kill scores a point for your team.",
                    "<score>\n    <kills>1</kills>\n</score>\n<time>10m</time>\n", items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["blitz"] = team_map("blitz", "Untitled Blitz Map", "Be the last team standing.",
                      "Blitz: one life each; the last team with players alive wins.",
                      "<blitz>\n    <lives>1</lives>\n</blitz>\n<time>10m</time>\n", items=FIGHT_ITEMS, basics=FIGHT_BASICS)
ONE_HIT = ['<item slot="0" unbreakable="true" enchantment="damage all:10" material="iron sword"/>',
           '<item slot="1" unbreakable="true" enchantment="arrow damage:10;arrow infinite:1" material="bow"/>',
           '<item slot="28" material="arrow"/>']
T["rage"] = team_map("rage", "Untitled Rage Map", "Every hit kills. Reach the kill limit first.",
                     "Rage: one-hit kills with an instant respawn.",
                     "<rage/>\n<score>\n    <limit>30</limit>\n    <kills>1</kills>\n</score>\n<time>10m</time>\n", items=ONE_HIT, basics=FIGHT_BASICS)
T["br"] = team_map("br", "Untitled Blitz: Rage Map", "One life, one hit. Be the last team standing.",
                   "Blitz: Rage: one-hit kills and a single life.",
                   "<rage/>\n<blitz>\n    <lives>1</lives>\n</blitz>\n<time>5m</time>\n", items=ONE_HIT, basics=FIGHT_BASICS)
T["scorebox"] = team_map("scorebox", "Untitled Scorebox Map", "Reach the enemy score box to earn points.",
                         "Scorebox: players score by reaching a box; kills also count.",
                         '<score>\n    <limit>20</limit>\n    <kills>1</kills>\n'
                         + "".join(f'    <box region="{short(o)}-box" points="5" filter="only-{short(i)}"/>\n' for (i, *_), (o, *_) in [(TEAMS2[0], TEAMS2[1]), (TEAMS2[1], TEAMS2[0])])
                         + "</score>\n<time>10m</time>\n",
                         region_extra="".join(f'    {cuboid(short(i) + "-box", pos(p)[0] * 2, 0, 2, 63, 67)}\n' for i, *_, p in TEAMS2), items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["bridge"] = team_map("bridge", "Untitled Bridge Map", "Cross the bridge and jump into the enemy goal.",
                       "Bridge: jump into the enemy goal to score.",
                       '<score>\n    <limit>5</limit>\n'
                       + "".join(f'    <box region="{short(o)}-goal" points="1" filter="only-{short(i)}"/>\n' for (i, *_), (o, *_) in [(TEAMS2[0], TEAMS2[1]), (TEAMS2[1], TEAMS2[0])])
                       + "</score>\n<time>15m</time>\n",
                       region_extra="".join(f'    {cuboid(short(i) + "-goal", pos(p)[0] + (8 if pos(p)[0] < 0 else -8), 0, 2, 55, 60)}\n' for i, *_, p in TEAMS2))

T["ffa"] = ffa_map("ffa", "Untitled FFA Map", "Get the most kills.", "Free for All: no teams; every kill scores.",
                   "<score>\n    <kills>1</kills>\n</score>\n<time>10m</time>\n")
T["arcade"] = ffa_map("arcade", "Untitled Arcade Map", "Describe the game here.",
                      "Arcade: a free-form minigame. Start from this free-for-all and add actions, variables and filters.",
                      "<score>\n    <kills>1</kills>\n</score>\n<time>5m</time>\n")
T["sg"] = ffa_map("sg", "Untitled SG Map", "Loot chests and be the last one standing.",
                  "Survival Games: one life each, loot from chests, last player alive wins.",
                  "<blitz>\n    <lives>1</lives>\n</blitz>\n<time>20m</time>\n",
                  items=['<item slot="0" material="wood sword"/>'])
T["skywars"] = ffa_map("skywars", "Untitled Skywars Map", "Fight across floating islands. Last one standing wins.",
                       "Skywars: each player starts on their own island with one life.",
                       "<blitz>\n    <lives>1</lives>\n</blitz>\n<time>15m</time>\n",
                       items=['<item slot="0" material="wood pickaxe"/>'])

T["infection"] = (header("infection", "Untitled Infection Map", "Humans: survive. Infected: infect every human.",
                         "Infection: humans who die respawn as infected. The humans win if anyone survives the time limit.")
                  + '''<teams>
    <team id="infected-team" color="dark green" plural="true" min="1" max="5">Infected</team>
    <team id="human-team" color="yellow" plural="true" min="1" max="40">Humans</team>
</teams>
<kits>
    <kit id="human-kit">
        <clear/>
        <item slot="0" unbreakable="true" material="iron sword"/>
    </kit>
    <kit id="infected-kit">
        <clear/>
        <item slot="0" unbreakable="true" material="stone sword"/>
        <helmet material="skull" damage="2"/>
    </kit>
    <kit id="infect-kit" force="true">
        <team-switch team="infected-team"/>
    </kit>
</kits>
<filters>
    <team id="only-infected">infected-team</team>
    <team id="only-human">human-team</team>
    <time id="after-30s">30s</time>
</filters>
<spawns>
    <spawn team="human-team" kit="human-kit">
        <regions>
            <point>0.5,64,0.5</point>
        </regions>
    </spawn>
    <spawn team="human-team" kit="infect-kit" filter="after-30s">
        <regions>
            <point>0.5,64,0.5</point>
        </regions>
    </spawn>
    <spawn team="infected-team" kit="infected-kit">
        <regions>
            <point>40.5,64,0.5</point>
        </regions>
    </spawn>
    <default yaw="0">
        <regions>
            <point>0.5,80,0.5</point>
        </regions>
    </default>
</spawns>
<blitz filter="never" join-filter="always"/>
<time>8m</time>
''' + FIGHT_BASICS + "</map>\n")

bed_destroyables = "".join(f'''    <destroyable id="{short(i)}-bed" name="{n} Bed" owner="{i}" materials="bed block">
        <region>
            <cuboid min="{pos(p)[0] * 2},64,{pos(p)[1] * 2}" max="{pos(p)[0] * 2 + 2},65,{pos(p)[1] * 2 + 1}"/>
        </region>
    </destroyable>
''' for i, _, n, p in TEAMS4)
T["bedwars"] = team_map("bedwars", "Untitled Bed Wars Map", "Break the enemy beds, then eliminate their players.",
                        "Bed Wars: you respawn while your bed stands. Shops and resource generators are left out: copy them from a published map.",
                        f'<destroyables repairable="false">\n{bed_destroyables}</destroyables>\n<blitz>\n    <lives>1</lives>\n</blitz>\n<time>30m</time>\n',
                        teams=TEAMS4, items=['<item slot="0" material="wood sword"/>'], basics=FIGHT_BASICS, max_=4)

os.makedirs(OUT, exist_ok=True)
for gm, xml in sorted(T.items()):
    with open(os.path.join(OUT, f"{gm}.xml"), "w") as f:
        f.write(xml)
print(len(T), "templates:", " ".join(sorted(T)))
