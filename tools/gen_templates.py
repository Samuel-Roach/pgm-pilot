"""Writes templates/<gamemode>.xml: one starter map.xml per PGM gamemode.

Each template has the modules its gamemode usually uses, following the
published maps in OvercastCommunity/CommunityMaps, but no areas: no spawn
points, regions or objectives are guessed. Those are drawn in the app.
Run: python3 tools/gen_templates.py
"""
import os

PROTO = "1.5.1"
OUT = os.path.join(os.path.dirname(__file__), "..", "templates")

TEAMS2 = [("red-team", "dark red", "Red"), ("blue-team", "blue", "Blue")]
TEAMS4 = [("red-team", "dark red", "Red"), ("blue-team", "blue", "Blue"),
          ("green-team", "dark green", "Green"), ("yellow-team", "yellow", "Yellow")]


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
<contributors>
    <contributor uuid="b03360db-b8cd-49de-8ba1-b7920c2238a9" contribution="PGM Pilot development"/> <!-- Obelistics -->
</contributors>
'''


def teams_xml(teams, max_=12):
    rows = "".join(f'    <team id="{i}" color="{c}" max="{max_}" max-overfill="{max_ + max_ // 3}">{n}</team>\n' for i, c, n in teams)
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


def spawns_xml():
    return "<spawns>\n</spawns>\n"


def team_filters(teams, extra=""):
    rows = "".join(f'    <team id="only-{short(i)}">{i}</team>\n' for i, *_ in teams)
    return f"<filters>\n{rows}{extra}</filters>\n"


def regions_xml():
    return "<regions>\n</regions>\n"


def empty(tag, attrs=""):
    return f"<{tag}{attrs}>\n</{tag}>\n"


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


def team_map(gm, title, objective, comment, modules, teams=TEAMS2, items=PVP_ITEMS, basics=BASICS, max_=12):
    return (header(gm, title, objective, comment) + teams_xml(teams, max_) + kit(items)
            + spawns_xml() + team_filters(teams) + regions_xml() + modules + basics + "</map>\n")


def ffa_map(gm, title, objective, comment, modules, items=FIGHT_ITEMS, max_=24):
    return (header(gm, title, objective, comment) + f'<players max="{max_}" colors="true"/>\n'
            + kit(items).replace(' team-color="true"', '') + spawns_xml() + regions_xml() + modules + FIGHT_BASICS + "</map>\n")


T = {}

# --- Objective modes -------------------------------------------------------
T["ctw"] = team_map("ctw", "Untitled CTW Map", "Capture the enemy wool and place it on your monument.",
                    "Capture the Wool: each team takes a wool from the enemy wool room to its monument.",
                    empty("wools") + "<maxbuildheight>100</maxbuildheight>\n")
T["rfw"] = team_map("rfw", "Untitled RFW Map", "Be the first team to bring your own wool home.",
                    "Race for Wool: each team races to capture its own wool.",
                    empty("wools"))
T["dtm"] = team_map("dtm", "Untitled DTM Map", "Destroy the enemy monument.",
                    "Destroy the Monument: break most of the enemy monument's blocks.",
                    empty("destroyables", ' materials="obsidian" completion="100%" repairable="false"'))
T["dtc"] = team_map("dtc", "Untitled DTC Map", "Leak lava from the enemy core.",
                    "Destroy the Core: break into the enemy core until its lava leaks.",
                    empty("cores", ' material="obsidian" leak="5"'))
T["mixed"] = team_map("mixed", "Untitled Mixed Map", "Capture the enemy wool and destroy the enemy monument.",
                      "Mixed: several objective types in one map, here wools and monuments.",
                      empty("wools") + empty("destroyables", ' materials="obsidian" repairable="false"'))
T["ad"] = team_map("ad", "Untitled Attack/Defend Map", "Attackers: destroy the monuments before time runs out. Defenders: hold out.",
                   "Attack/Defend: one team attacks the objectives, the other defends them until time runs out.",
                   empty("destroyables", ' materials="obsidian" repairable="false"') + "<time>10m</time>\n",
                   teams=[("attackers", "red", "Attackers"), ("defenders", "blue", "Defenders")])
T["ctf"] = team_map("ctf", "Untitled CTF Map", "Take the enemy flag back to your base.",
                    "Capture the Flag: carry the enemy flag into your net. First to the score limit wins.",
                    empty("flags") + "<score>\n    <limit>3</limit>\n</score>\n<time>15m</time>\n")
T["kotf"] = team_map("kotf", "Untitled KotF Map", "Hold the enemy flag to earn points.",
                     "King of the Flag: carrying the enemy flag earns points over time.",
                     empty("flags") + "<score>\n    <limit>300</limit>\n    <kills>1</kills>\n</score>\n<time>15m</time>\n",
                     items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["ffb"] = team_map("ffb", "Untitled Flag Football Map", "Carry the ball into the enemy end zone.",
                    "Flag Football: one neutral flag; score by carrying it into the enemy end zone.",
                    empty("flags") + "<score>\n    <limit>5</limit>\n</score>\n<time>10m</time>\n",
                    items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["koth"] = team_map("koth", "Untitled KotH Map", "Hold the hill to score points.",
                     "King of the Hill: owning a hill earns points every second.",
                     empty("control-points", ' capture-time="10s" neutral-state="true" permanent="false" incremental="true" points="1"')
                     + "<score>\n    <limit>300</limit>\n</score>\n<time>15m</time>\n", items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["cp"] = team_map("cp", "Untitled CP Map", "Capture and hold the point.",
                   "Control the Point: capture the single point and hold it to score.",
                   empty("control-points", ' capture-time="15s" neutral-state="true" permanent="false" points="1"')
                   + "<score>\n    <limit>200</limit>\n</score>\n<time>15m</time>\n", items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["5cp"] = team_map("5cp", "Untitled 5CP Map", "Capture all five control points.",
                    "5 Control Points: push through the points in a line and own all five.",
                    empty("control-points", ' capture-time="15s" neutral-state="true" permanent="false" required="true"') + "<time>20m</time>\n",
                    items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["payload"] = team_map("payload", "Untitled Payload Map", "Attackers: push the payload to the end of the track. Defenders: stop them.",
                        "Payload: attackers escort a minecart along a rail track; defenders hold it back.",
                        empty("payloads", ' capture-filter="only-attackers" radius="3.5" permanent="true" show-progress="true" neutral-state="true"') + "<time>10m</time>\n",
                        teams=[("attackers", "red", "Attackers"), ("defenders", "blue", "Defenders")], items=FIGHT_ITEMS, basics=FIGHT_BASICS)

# --- Fighting modes --------------------------------------------------------
T["tdm"] = team_map("tdm", "Untitled TDM Map", "Kill the most enemies before time runs out.",
                    "Team Deathmatch: each kill scores a point for your team.",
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
                         "Scorebox: players score by reaching a box; kills also count. Add a <box> to <score> for each box you draw.",
                         "<score>\n    <limit>20</limit>\n    <kills>1</kills>\n</score>\n<time>10m</time>\n", items=FIGHT_ITEMS, basics=FIGHT_BASICS)
T["bridge"] = team_map("bridge", "Untitled Bridge Map", "Cross the bridge and jump into the enemy goal.",
                       "Bridge: jump into the enemy goal to score. Add a <box> to <score> for each goal you draw.",
                       "<score>\n    <limit>5</limit>\n</score>\n<time>15m</time>\n")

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
</spawns>
<regions>
</regions>
<blitz filter="never" join-filter="always"/>
<time>8m</time>
''' + FIGHT_BASICS + "</map>\n")

T["bedwars"] = team_map("bedwars", "Untitled Bed Wars Map", "Break the enemy beds, then eliminate their players.",
                        "Bed Wars: you respawn while your bed stands. Shops and resource generators are left out: copy them from a published map.",
                        empty("destroyables", ' materials="bed block" repairable="false"') + '<blitz>\n    <lives>1</lives>\n</blitz>\n<time>30m</time>\n',
                        teams=TEAMS4, items=['<item slot="0" material="wood sword"/>'], basics=FIGHT_BASICS, max_=4)

os.makedirs(OUT, exist_ok=True)
for gm, xml in sorted(T.items()):
    with open(os.path.join(OUT, f"{gm}.xml"), "w") as f:
        f.write(xml)
print(len(T), "templates:", " ".join(sorted(T)))
