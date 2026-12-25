use crate::edit::{apply_edits, set_attr, set_text};
use crate::pgm::{FeatureIndex, Namespace, RenameError, insert_filters, outline, rename, team_only_filters};
use crate::syntax::{Document, NodeId};

const MAP: &str = r#"<?xml version="1.0"?>
<map proto="1.5.0">
    <name>Harbour Wars</name>
    <!-- keep this comment -->
    <teams>
        <team id="red" color="dark red" max="12">Red</team>
        <team id="blue"   color="blue" max="12"  >Blue</team>
    </teams>
    <kits>
        <kit id="spawn-kit"/>
        <kit id="red-kit" parents="spawn-kit, extra"/>
    </kits>
    <spawns>
        <spawn team="red" kit="red-kit">
            <regions><region id="red-spawn"/></regions>
        </spawn>
    </spawns>
    <regions>
        <cuboid id="red-spawn" min="6,14,24" max="14,18,36"/>
        <union id="monuments"><region id="red-spawn"/></union>
        <apply region="red-spawn" enter="only-red" message="Red only"/>
    </regions>
    <filters>
        <team id="only-red">red</team>
        <all id="red-until-captured">
            <filter id="only-red"/>
            <not><objective>red-wool</objective></not>
        </all>
    </filters>
</map>
"#;

fn find(doc: &Document, name: &str, id: &str) -> NodeId {
    doc.elements()
        .find(|&e| doc.name(e) == Some(name) && doc.attr_value(e, "id").as_deref() == Some(id))
        .unwrap_or_else(|| panic!("no <{name} id={id}>"))
}

#[test]
fn round_trip_is_exact() {
    let doc = Document::parse(MAP);
    assert_eq!(doc.text, MAP);
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);
    let root = doc.root_element().unwrap();
    assert_eq!(doc.name(root), Some("map"));
}

#[test]
fn broken_xml_still_parses_losslessly() {
    let inputs = [
        "<map><teams><team id=\"red\" max=\"12\">Red</teams></map>",
        "<map proto=\"1.5\"><name>Unclosed",
        "<map><region id=red/></map>",
        "<map></nope></map>",
        "<map><a b=\"unterminated></map>",
        "<map><!-- open comment",
        "<<<>>> & </",
        "",
        "<map><team id=\"a\" id=\"b\"/></map>",
    ];
    for input in inputs {
        let doc = Document::parse(input);
        assert_eq!(doc.text, input);
        // Ranges stay in bounds and on char boundaries.
        for n in &doc.nodes {
            assert!(n.range.end <= input.len());
            let _ = &input[n.range.clone()];
        }
    }
    assert!(Document::parse("<map><teams></map>").has_errors());
    assert!(Document::parse("<map><team id=\"a\" id=\"b\"/></map>").has_errors());
}

#[test]
fn set_attr_changes_only_the_value() {
    let doc = Document::parse(MAP);
    let blue = find(&doc, "team", "blue");
    let edit = set_attr(&doc, blue, "max", "16").unwrap();
    let out = apply_edits(&doc.text, &[edit]);
    assert!(out.contains(r#"<team id="blue"   color="blue" max="16"  >Blue</team>"#));
    assert_eq!(out.len(), MAP.len());
}

#[test]
fn set_attr_adds_missing_attribute() {
    let doc = Document::parse(MAP);
    let red = find(&doc, "team", "red");
    let out = apply_edits(&doc.text, &[set_attr(&doc, red, "max-overfill", "16").unwrap()]);
    assert!(out.contains(r#"<team id="red" color="dark red" max="12" max-overfill="16">Red</team>"#));
    let kit = find(&doc, "kit", "spawn-kit");
    let out = apply_edits(&doc.text, &[set_attr(&doc, kit, "force", "true").unwrap()]);
    assert!(out.contains(r#"<kit id="spawn-kit" force="true"/>"#));
}

#[test]
fn set_text_escapes() {
    let doc = Document::parse(MAP);
    let name = doc.elements().find(|&e| doc.name(e) == Some("name")).unwrap();
    let out = apply_edits(&doc.text, &[set_text(&doc, name, "Harbour & <Wars>").unwrap()]);
    assert!(out.contains("<name>Harbour &amp; &lt;Wars></name>"));
    let again = Document::parse(&out);
    let name = again.elements().find(|&e| again.name(e) == Some("name")).unwrap();
    assert_eq!(again.simple_text(name).unwrap(), "Harbour & <Wars>");
}

#[test]
fn index_finds_definitions_and_every_reference_form() {
    let doc = Document::parse(MAP);
    let index = FeatureIndex::build(&doc);
    assert!(index.definition(Namespace::Region, "red-spawn").is_some());
    assert!(index.definition(Namespace::Filter, "only-red").is_some());
    assert!(index.definition(Namespace::Team, "red").is_some());
    // <region id="red-spawn"/> twice, plus region="red-spawn".
    assert_eq!(index.references_to(Namespace::Region, "red-spawn").count(), 3);
    // team="red" and <team id="only-red">red</team>.
    assert_eq!(index.references_to(Namespace::Team, "red").count(), 2);
    assert_eq!(index.references_to(Namespace::Kit, "spawn-kit").count(), 1);
    assert_eq!(index.references_to(Namespace::Objective, "red-wool").count(), 1);
    assert!(index.duplicates().is_empty());
}

#[test]
fn rename_region_everywhere_and_nothing_else() {
    let doc = Document::parse(MAP);
    let edits = rename(&doc, Namespace::Region, "red-spawn", "red-base").unwrap();
    assert_eq!(edits.len(), 4);
    let out = apply_edits(&doc.text, &edits);
    assert!(!out.contains("red-spawn"));
    assert_eq!(out.matches("red-base").count(), 4);
    assert!(out.contains("<!-- keep this comment -->"));
    // Renaming the team `red` must not touch the region or the filter id.
    let doc2 = Document::parse(&out);
    let out2 = apply_edits(&doc2.text, &rename(&doc2, Namespace::Team, "red", "crimson").unwrap());
    assert!(out2.contains(r#"<team id="crimson" color="dark red""#));
    assert!(out2.contains(r#"<spawn team="crimson""#));
    assert!(out2.contains(r#"<team id="only-red">crimson</team>"#));
    assert!(out2.contains("red-base"));
}

#[test]
fn rename_kit_inside_comma_list() {
    let doc = Document::parse(MAP);
    let out = apply_edits(&doc.text, &rename(&doc, Namespace::Kit, "spawn-kit", "base").unwrap());
    assert!(out.contains(r#"parents="base, extra""#));
}

#[test]
fn rename_rejects_clashes_and_bad_ids() {
    let doc = Document::parse(MAP);
    assert_eq!(rename(&doc, Namespace::Team, "red", "blue"), Err(RenameError::AlreadyExists));
    assert_eq!(rename(&doc, Namespace::Team, "red", "a,b"), Err(RenameError::InvalidId));
    assert_eq!(rename(&doc, Namespace::Team, "red", " padded"), Err(RenameError::InvalidId));
    assert!(rename(&doc, Namespace::Team, "red", "red team").is_ok());
    assert_eq!(rename(&doc, Namespace::Team, "green", "x"), Err(RenameError::NotFound));
}

#[test]
fn quick_team_filters_fill_gaps_only() {
    let doc = Document::parse(MAP);
    let quick = team_only_filters(&doc);
    assert_eq!(quick.len(), 1, "red already has one");
    assert_eq!(quick[0].xml, r#"<team id="only-blue">blue</team>"#);
    let out = apply_edits(&doc.text, &[insert_filters(&doc, &quick).unwrap()]);
    assert!(out.contains("        <team id=\"only-blue\">blue</team>\n    </filters>"), "{out}");
    let doc2 = Document::parse(&out);
    assert!(doc2.diagnostics.is_empty());
    assert!(team_only_filters(&doc2).is_empty());
}

#[test]
fn quick_filters_create_filters_module_when_missing() {
    let src = "<map proto=\"1.5.0\">\n  <teams>\n    <team id=\"red-team\" color=\"red\" max=\"8\">Red</team>\n  </teams>\n</map>\n";
    let doc = Document::parse(src);
    let quick = team_only_filters(&doc);
    assert_eq!(quick[0].id, "only-red");
    let out = apply_edits(&doc.text, &[insert_filters(&doc, &quick).unwrap()]);
    assert!(out.contains("  <filters>\n      <team id=\"only-red\">red-team</team>\n  </filters>\n</map>"), "{out}");
}

#[test]
fn outline_lists_modules_and_ids() {
    let doc = Document::parse(MAP);
    let labels: Vec<String> = outline(&doc).into_iter().map(|i| i.label).collect();
    assert!(labels.contains(&"name: Harbour Wars".to_string()));
    assert!(labels.contains(&"teams · 2".to_string()));
    assert!(labels.contains(&"cuboid red-spawn".to_string()));
}

#[test]
fn element_at_finds_innermost() {
    let doc = Document::parse(MAP);
    let at = MAP.find("min=\"6,14,24\"").unwrap();
    let el = doc.element_at(at).unwrap();
    assert_eq!(doc.attr_value(el, "id").as_deref(), Some("red-spawn"));
    assert_eq!(doc.name(el), Some("cuboid"));
}

#[test]
fn every_gamemode_template_is_clean() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("xml") {
            continue;
        }
        count += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        let doc = Document::parse(&text);
        let name = path.display();
        assert!(doc.diagnostics.is_empty(), "{name}: {:?}", doc.diagnostics);
        let index = FeatureIndex::build(&doc);
        let unresolved: Vec<_> = index.unresolved(false).iter().map(|r| format!("{:?} {}", r.ns, r.id)).collect();
        assert!(unresolved.is_empty(), "{name}: unresolved {unresolved:?}");
        assert!(index.duplicates().is_empty(), "{name}: duplicate ids");
        let gm = path.file_stem().unwrap().to_str().unwrap();
        let root = doc.root_element().unwrap();
        let tag = doc.child_elements(root).find(|&c| doc.name(c) == Some("gamemode")).and_then(|g| doc.simple_text(g));
        assert_eq!(tag.as_deref().map(str::trim), Some(gm), "{name}: <gamemode> must match the file name");
        let credits = crate::model::meta(&doc).contributors;
        assert!(credits.iter().any(|c| c.uuid.as_deref() == Some("b03360db-b8cd-49de-8ba1-b7920c2238a9") && c.contribution.as_deref() == Some("PGM Pilot development")), "{name}: credits Obelistics");
        assert!(team_only_filters(&doc).is_empty() || gm == "ffa" || gm == "arcade" || gm == "sg" || gm == "skywars", "{name}: missing only-team filters");
    }
    assert_eq!(count, 25, "one template per PGM gamemode");
}

mod model_tests {
    use crate::apply_edits;
    use crate::model::{Role, Shape, add_author, filter_suggestions, meta, remove_person, set_header_text, shapes};
    use crate::syntax::Document;

    const SRC: &str = "<map proto=\"1.5.1\">\n    <name>Old</name>\n    <gamemode>ctw</gamemode>\n    <teams>\n        <team id=\"red-team\" color=\"red\">Red</team>\n    </teams>\n    <spawns>\n        <spawn team=\"red-team\"><regions><point>1.5,64,2.5</point></regions></spawn>\n    </spawns>\n    <regions>\n        <cuboid id=\"red-spawn\" min=\"0,0,0\" size=\"4,4,4\"/>\n        <circle id=\"mid\" center=\"0,0\" radius=\"oo\"/>\n        <apply enter=\"only-red\" region=\"red-spawn\"/>\n    </regions>\n</map>\n";

    #[test]
    fn header_edits() {
        let doc = Document::parse(SRC);
        let m = meta(&doc);
        assert_eq!(m.name.as_deref(), Some("Old"));
        assert_eq!(m.gamemodes, vec!["ctw".to_string()]);
        let e = set_header_text(&doc, "name", "A & B").unwrap();
        let t = apply_edits(SRC, &[e]);
        assert!(t.contains("<name>A &amp; B</name>"));
        // A missing <version> goes after <name>, with the same indent.
        let e = set_header_text(&doc, "version", "1.0.0").unwrap();
        let t = apply_edits(SRC, &[e]);
        assert!(t.contains("<name>Old</name>\n    <version>1.0.0</version>\n    <gamemode>"), "{t}");
        // A missing <authors> is created after the gamemode.
        let e = add_author(&doc, "abc", "Steve").unwrap();
        let t = apply_edits(SRC, &[e]);
        assert!(t.contains("<gamemode>ctw</gamemode>\n    <authors>\n        <author uuid=\"abc\"/> <!-- Steve -->\n    </authors>\n"), "{t}");
        let doc2 = Document::parse(&t);
        let m = meta(&doc2);
        assert_eq!(m.authors[0].name.as_deref(), Some("Steve"));
        let e = add_author(&doc2, "def", "Alex").unwrap();
        let t2 = apply_edits(&t, &[e]);
        let doc3 = Document::parse(&t2);
        let authors = meta(&doc3).authors;
        assert_eq!(authors.len(), 2);
        let t3 = apply_edits(&t2, &[remove_person(&doc3, authors[0].element)]);
        assert!(!t3.contains("Steve") && t3.contains("<!-- Alex -->"), "{t3}");
    }

    #[test]
    fn shapes_and_roles() {
        let doc = Document::parse(SRC);
        let s = shapes(&doc);
        let spawn = s.iter().find(|s| s.id.as_deref() == Some("red-spawn")).unwrap();
        assert_eq!(spawn.shape, Shape::Cuboid { min: [0., 0., 0.], max: [4., 4., 4.] });
        // Its name says spawn, but only an enter rule uses it: roles come from use, teams from names.
        assert_eq!(spawn.role, Role::Protection);
        assert_eq!(spawn.team.as_deref(), Some("red-team"));
        let point = s.iter().find(|s| s.kind == "point").unwrap();
        assert_eq!((point.role, point.team.as_deref()), (Role::Spawn, Some("red-team")));
        let mid = s.iter().find(|s| s.id.as_deref() == Some("mid")).unwrap();
        assert!(matches!(mid.shape, Shape::Circle { radius, .. } if radius.is_infinite()));
    }

    #[test]
    fn only_spawns_take_their_team_colour() {
        let doc = Document::parse("<map>\n<teams>\n<team id=\"blue-team\" color=\"blue\">Blue</team>\n</teams>\n<regions>\n<cuboid id=\"light-blue-wool-room\" min=\"0,0,0\" max=\"1,1,1\"/>\n<cuboid id=\"blue-wool-room\" min=\"0,0,0\" max=\"1,1,1\"/>\n<cuboid id=\"blue-spawn\" min=\"0,0,0\" max=\"1,1,1\"/>\n<apply region=\"light-blue-wool-room\" enter=\"only-blue\"/>\n<apply region=\"blue-wool-room\" enter=\"only-blue\"/>\n</regions>\n<spawns>\n<spawn team=\"blue-team\" region=\"blue-spawn\"/>\n</spawns>\n<wools>\n<wool team=\"blue-team\" color=\"light blue\" location=\"0,0,0\">\n<monument><block id=\"light-blue-monument\">0,0,0</block></monument>\n</wool>\n</wools>\n</map>");
        let s = shapes(&doc);
        let get = |id: &str| s.iter().find(|s| s.id.as_deref() == Some(id)).unwrap();
        // A shade of a team's colour isn't the team.
        assert_eq!(get("light-blue-wool-room").team, None);
        assert_eq!(get("blue-wool-room").team.as_deref(), Some("blue-team"));
        // Rooms and objectives show their role, even with a team; spawns show their team.
        assert_eq!((get("blue-wool-room").role, get("blue-wool-room").colour_team()), (Role::Protection, None));
        assert_eq!((get("light-blue-monument").role, get("light-blue-monument").colour_team()), (Role::Objective, None));
        assert_eq!((get("blue-spawn").role, get("blue-spawn").colour_team()), (Role::Spawn, Some("blue-team")));
    }

    #[test]
    fn kit_applies_make_kit_areas() {
        let doc = Document::parse("<map>\n<regions>\n<cuboid id=\"a\" min=\"0,0,0\" max=\"1,1,1\"/>\n<cuboid id=\"b\" min=\"0,0,0\" max=\"1,1,1\"/>\n<apply kit=\"k\" region=\"a\"/>\n<apply kit=\"k\" enter=\"never\" region=\"b\"/>\n</regions>\n</map>");
        let s = shapes(&doc);
        let role = |id: &str| s.iter().find(|s| s.id.as_deref() == Some(id)).unwrap().role;
        assert_eq!(role("a"), Role::KitArea);
        assert_eq!(role("b"), Role::Protection);
    }

    #[test]
    fn suggestions_skip_existing() {
        let doc = Document::parse(SRC);
        let ids: Vec<_> = filter_suggestions(&doc).into_iter().map(|q| q.id).collect();
        assert_eq!(ids, ["only-red", "not-red", "not-void", "deny-players", "participating", "alive"]);
    }
}

mod region_tests {
    use crate::apply_edits;
    use crate::model::{Shape, shapes};
    use crate::regions::{add_team_spawn, format_num, insert_region, remove_element, set_shape, shape_xml, unique_id};
    use crate::syntax::Document;

    const SRC: &str = "<map proto=\"1.5.1\">\n    <name>Test</name>\n    <regions>\n        <cuboid id=\"red-spawn\" min=\"0,0,0\" size=\"4,4,4\"/> <!-- keep -->\n        <cylinder id=\"hill\" base=\"0.5,10,0.5\" radius=\"3\" height=\"2\"/>\n    </regions>\n</map>\n";

    #[test]
    fn numbers() {
        assert_eq!(format_num(4.0), "4");
        assert_eq!(format_num(-4.5), "-4.5");
        assert_eq!(format_num(0.1 + 0.2), "0.3");
        assert_eq!(format_num(f64::INFINITY), "oo");
        assert_eq!(format_num(f64::NEG_INFINITY), "-oo");
    }

    #[test]
    fn insert_and_reshape() {
        let doc = Document::parse(SRC);
        assert_eq!(unique_id(&doc, "red-spawn"), "red-spawn-2");
        assert_eq!(unique_id(&doc, "region"), "region");
        let xml = shape_xml("box", &Shape::Cuboid { min: [5., 1., 5.], max: [1., 3., 2.] });
        assert_eq!(xml, "<cuboid id=\"box\" min=\"1,1,2\" max=\"5,3,5\"/>");
        let t = apply_edits(SRC, &[insert_region(&doc, &xml).unwrap()]);
        assert!(t.contains("height=\"2\"/>\n        <cuboid id=\"box\" min=\"1,1,2\" max=\"5,3,5\"/>\n    </regions>"), "{t}");
        let doc = Document::parse(&t);
        assert!(doc.diagnostics.is_empty());

        // A cuboid written with size keeps size.
        let el = shapes(&doc).into_iter().find(|s| s.id.as_deref() == Some("red-spawn")).unwrap().element;
        let t2 = apply_edits(&t, &set_shape(&doc, el, &Shape::Cuboid { min: [0., 0., 0.], max: [8., 4., 2.] }));
        assert!(t2.contains("<cuboid id=\"red-spawn\" min=\"0,0,0\" size=\"8,4,2\"/> <!-- keep -->"), "{t2}");
        let el = shapes(&doc).into_iter().find(|s| s.id.as_deref() == Some("hill")).unwrap().element;
        let t3 = apply_edits(&t, &set_shape(&doc, el, &Shape::Cylinder { base: [1.5, 10., 1.5], radius: 4.5, height: 3. }));
        assert!(t3.contains("<cylinder id=\"hill\" base=\"1.5,10,1.5\" radius=\"4.5\" height=\"3\"/>"), "{t3}");

        // Removing takes the whole line, with its comment.
        let el = shapes(&doc).into_iter().find(|s| s.id.as_deref() == Some("red-spawn")).unwrap().element;
        let t4 = apply_edits(&t, &[remove_element(&doc, el)]);
        assert!(!t4.contains("red-spawn") && !t4.contains("keep"), "{t4}");
        assert!(t4.contains("<regions>\n        <cylinder"), "{t4}");
    }

    #[test]
    fn regions_and_spawns_created_when_missing() {
        let src = "<map proto=\"1.5.1\">\n  <name>Bare</name>\n</map>\n";
        let doc = Document::parse(src);
        let t = apply_edits(src, &[insert_region(&doc, "<point id=\"p\">1,2,3</point>").unwrap()]);
        assert_eq!(t, "<map proto=\"1.5.1\">\n  <name>Bare</name>\n  <regions>\n    <point id=\"p\">1,2,3</point>\n  </regions>\n</map>\n");
        let doc = Document::parse(&t);
        let el = shapes(&doc)[0].element;
        let t2 = apply_edits(&t, &set_shape(&doc, el, &Shape::Point([4., 5., 6.5])));
        assert!(t2.contains("<point id=\"p\">4,5,6.5</point>"));
        let t3 = apply_edits(&t, &[add_team_spawn(&doc, "red-team", "p").unwrap()]);
        assert!(t3.contains("  <spawns>\n    <spawn team=\"red-team\" region=\"p\"/>\n  </spawns>\n"), "{t3}");
    }
}

#[test]
fn people_move_between_authors_and_contributors() {
    let xml = "<map proto=\"1.5.0\">\n    <name>X</name>\n    <authors>\n        <author uuid=\"a-1\"/> <!-- Alice -->\n        <author uuid=\"b-2\"/> <!-- Bob -->\n    </authors>\n</map>";
    let doc = crate::Document::parse(xml);
    let meta = crate::model::meta(&doc);
    let bob = meta.authors.iter().find(|a| a.uuid.as_deref() == Some("b-2")).unwrap();
    let out = crate::edit::apply_edits(xml, &crate::model::move_person(&doc, bob, true));
    let doc = crate::Document::parse(&out);
    assert!(!doc.has_errors(), "{out}");
    let meta = crate::model::meta(&doc);
    assert_eq!(meta.authors.len(), 1);
    assert_eq!(meta.contributors.len(), 1);
    assert_eq!(meta.contributors[0].uuid.as_deref(), Some("b-2"));
    assert_eq!(meta.contributors[0].name.as_deref(), Some("Bob"));
}

#[test]
fn built_in_regions_and_filters_resolve() {
    let doc = Document::parse("<map>\n<regions>\n<apply region=\"everywhere\" block=\"never\"/>\n<apply region=\"nowhere\" enter=\"always\"/>\n<apply region=\"nope\" enter=\"never\"/>\n</regions>\n</map>");
    let index = FeatureIndex::build(&doc);
    let missing: Vec<&str> = index.unresolved(false).iter().map(|r| r.id.as_str()).collect();
    assert_eq!(missing, vec!["nope"]);
}

#[test]
fn turned_copies() {
        use crate::model::Shape;
        use crate::regions::{Turn, copy_id, duplicate_xml, turn_shape};
        let c = [0., 0.];
        // A quarter turn clockwise takes east to south.
        assert_eq!(Turn::Cw90.apply(10., 0., c), (0., 10.));
        assert_eq!(Turn::Half.apply(10., 5., c), (-10., -5.));
        let cube = Shape::Cuboid { min: [2., 0., 4.], max: [6., 10., 8.] };
        assert_eq!(turn_shape(&cube, Turn::Half, c), Shape::Cuboid { min: [-6., 0., -8.], max: [-2., 10., -4.] });
        assert_eq!(turn_shape(&cube, Turn::MirrorX, c), Shape::Cuboid { min: [-6., 0., 4.], max: [-2., 10., 8.] });
        // The block at 0..1 turned half about 0 is the block at -1..0.
        assert_eq!(turn_shape(&Shape::Block([0., 5., 0.]), Turn::Half, c), Shape::Block([-1., 5., -1.]));
        assert_eq!(turn_shape(&Shape::Block([0., 5., 0.]), Turn::Cw90, c), Shape::Block([-1., 5., 0.]));
        // Yaw follows: facing south (0) turned clockwise faces west (90).
        assert_eq!(Turn::Cw90.yaw(0.), 90.);
        assert_eq!(Turn::Half.yaw(90.), -90.);

        let doc = Document::parse(r#"<map><teams><team id="red-team"/><team id="blue-team"/></teams><regions><cuboid id="red-spawn" min="2,0,4" max="6,10,8"/><union id="red-base"><region id="red-spawn"/><cuboid min="0,0,0" max="1,1,1"/></union></regions></map>"#);
        let base = doc.elements().find(|&e| doc.attr_value(e, "id").as_deref() == Some("red-base")).unwrap();
        let mut taken = Vec::new();
        let mut extra = Vec::new();
        let xml = duplicate_xml(&doc, base, Turn::Half, c, &mut |old| {
            let id = copy_id(&doc, old, true, &taken);
            taken.push(id.clone());
            id
        }, &mut extra)
        .unwrap();
        assert!(xml.starts_with("<union id=\"blue-base\">"), "{xml}");
        assert!(xml.contains("<region id=\"blue-spawn\"/>"), "{xml}");
        assert!(xml.contains("<cuboid min=\"-1,0,-1\" max=\"0,1,0\"/>"), "{xml}");
        assert_eq!(extra, vec!["<cuboid id=\"blue-spawn\" min=\"-6,0,-8\" max=\"-2,10,-4\"/>".to_string()]);
        // In place keeps the members and every attribute.
        let spawn = doc.elements().find(|&e| doc.attr_value(e, "id").as_deref() == Some("red-spawn")).unwrap();
        let same = duplicate_xml(&doc, spawn, Turn::InPlace, c, &mut |old| copy_id(&doc, old, false, &[]), &mut Vec::new()).unwrap();
        assert_eq!(same, "<cuboid id=\"red-spawn-copy\" min=\"2,0,4\" max=\"6,10,8\"/>");
    }

#[test]
fn spawn_facings_inherit_and_follow_regions() {
    let doc = Document::parse(r#"<map><spawns yaw="90"><spawn team="red" region="red-spawn"/><spawn team="blue" yaw="-90" pitch="10"><point>0,64,0</point></spawn><default><point>5,70,5</point></default></spawns><regions><cuboid id="red-spawn" min="0,0,0" max="4,4,4"/></regions></map>"#);
    let f = crate::model::spawn_facings(&doc);
    let angles: Vec<(f64, f64)> = f.iter().map(|x| (x.2, x.3)).collect();
    assert_eq!(angles, vec![(90., 0.), (-90., 10.), (90., 0.)]);
    assert_eq!(doc.name(f[0].0), Some("cuboid"));
}

#[test]
fn elements_move_with_their_lines() {
    let text = "<spawns>\n    <spawn team=\"a\"/>\n    <spawn team=\"b\"/>\n    <spawn team=\"c\"/>\n</spawns>";
    let doc = Document::parse(text);
    let spawns: Vec<_> = doc.elements().filter(|&e| doc.name(e) == Some("spawn")).collect();
    let moved = crate::edit::apply_edits(text, &crate::regions::move_element(&doc, spawns[2], spawns[0], false));
    assert_eq!(moved, "<spawns>\n    <spawn team=\"c\"/>\n    <spawn team=\"a\"/>\n    <spawn team=\"b\"/>\n</spawns>");
    let moved = crate::edit::apply_edits(text, &crate::regions::move_element(&doc, spawns[0], spawns[2], true));
    assert_eq!(moved, "<spawns>\n    <spawn team=\"b\"/>\n    <spawn team=\"c\"/>\n    <spawn team=\"a\"/>\n</spawns>");
}

#[test]
fn duplicates_follow_their_original_with_fresh_ids() {
    let text = "<map>\n  <filters>\n    <all id=\"only-red\">\n      <team id=\"inner\">red</team>\n    </all>\n  </filters>\n</map>\n";
    let doc = crate::syntax::Document::parse(text);
    let el = doc.elements().find(|&n| doc.name(n) == Some("all")).unwrap();
    let (edit, id) = crate::regions::duplicate_after(&doc, el).unwrap();
    assert_eq!(id.as_deref(), Some("only-red-copy"));
    let out = crate::edit::apply_edits(text, &[edit]);
    assert!(out.contains("    </all>\n    <all id=\"only-red-copy\">\n      <team id=\"inner-copy\">red</team>\n    </all>\n  </filters>"), "{out}");
}

#[test]
fn modes_are_picked_by_id_with_spaces() {
    let text = "<map>\n<cores modes=\"gold-mode glass-mode\"><core team=\"red\" region=\"c\"/></cores>\n<modes>\n<mode id=\"gold-mode\" after=\"10m\" material=\"gold block\"/>\n<mode id=\"glass-mode\" after=\"15m\" material=\"glass\"/>\n</modes>\n</map>\n";
    let doc = crate::syntax::Document::parse(text);
    let index = crate::pgm::FeatureIndex::build(&doc);
    for id in ["gold-mode", "glass-mode"] {
        assert!(index.definition(crate::pgm::Namespace::Mode, id).is_some(), "{id} defined");
        assert_eq!(index.references_to(crate::pgm::Namespace::Mode, id).count(), 1, "{id} used");
    }
}

#[test]
fn filter_formulas_name_only_their_leaves() {
    use crate::pgm::filter_names;
    let ids = |s: &str| filter_names(s, 0).into_iter().map(|(id, r)| { assert_eq!(&s[r.clone()], id); id }).collect::<Vec<_>>();
    assert_eq!(ids("only-red"), ["only-red"]);
    assert_eq!(ids("deny(void)"), ["void"]);
    assert_eq!(ids("all(a, not(b), any(c,d))"), ["a", "b", "c", "d"]);
    assert_eq!(ids("not ( alive )"), ["alive"]);
    assert_eq!(ids("all(\"red spawn\", score=5..)"), ["red spawn"]);
    assert!(ids("score=5..").is_empty());
    assert!(ids("one()").is_empty());

    let xml = "<map proto=\"1.5.0\">\n<teams><team id=\"red\">Red</team></teams>\n<filters><team id=\"only-red\">red</team></filters>\n<regions><apply enter=\"deny(void)\" leave=\"all(only-red, not(gone))\"/></regions>\n</map>";
    let doc = Document::parse(xml);
    let index = FeatureIndex::build(&doc);
    let unknown: Vec<_> = index.unresolved(false).iter().map(|r| r.id.clone()).collect();
    assert_eq!(unknown, ["void", "gone"]);
    // A rename reaches the name inside a formula.
    let edits = rename(&doc, Namespace::Filter, "only-red", "red-only").unwrap();
    assert!(apply_edits(xml, &edits).contains("leave=\"all(red-only, not(gone))\""));
}

#[test]
fn regions_and_teams_are_filters_too() {
    let xml = "<map proto=\"1.5.0\">\n<teams><team id=\"red-team\">Red</team></teams>\n<regions><cuboid id=\"spawn\" min=\"0,0,0\" max=\"1,1,1\"/>\n<apply enter=\"deny(red-team)\" use=\"not(spawn)\" block=\"blue-team\" region=\"spawn\"/></regions>\n</map>";
    let doc = Document::parse(xml);
    let index = FeatureIndex::build(&doc);
    let unknown: Vec<_> = index.unresolved(false).iter().map(|r| r.id.clone()).collect();
    assert_eq!(unknown, ["blue-team"]);
    assert_eq!(index.uses_of(Namespace::Region, "spawn").len(), 2);
    let out = apply_edits(xml, &rename(&doc, Namespace::Team, "red-team", "reds").unwrap());
    assert!(out.contains("enter=\"deny(reds)\""), "{out}");
}

#[test]
fn one_id_per_variant_is_not_a_clash() {
    let xml = "<map>\n<if variant=\"default\"><constant id=\"dmg\">2</constant></if>\n<if variant=\"christmas\"><constant id=\"dmg\">1</constant></if>\n<filters><always id=\"x\"/><never id=\"x\"/></filters>\n</map>";
    let doc = Document::parse(xml);
    let index = FeatureIndex::build(&doc);
    let real: Vec<_> = index.duplicates().into_iter().filter(|(a, b)| !crate::pgm::in_separate_branches(&doc, a.element, b.element)).map(|(a, _)| a.id.clone()).collect();
    assert_eq!(real, ["x"]);
}

#[test]
fn a_spawn_can_face_a_region_defined_elsewhere() {
    let xml = "<map>\n<spawns><default><regions><region id=\"obs\" yaw=\"180\"/></regions></default></spawns>\n<regions><point id=\"obs\">0,10,0</point></regions>\n</map>";
    let doc = Document::parse(xml);
    let index = FeatureIndex::build(&doc);
    assert!(index.duplicates().is_empty());
    assert!(index.unresolved(false).is_empty());
    let facings = crate::model::spawn_facings(&doc);
    assert_eq!(facings.len(), 1);
    assert_eq!(facings[0].2, 180.);
}
