use std::sync::Arc;

use eng_assets::{
    AssetError, Clip, Font, Image, Items, Library, Map, Mesh, Removed, Sprite, Vertex, share,
};

const KINDS: [&str; 6] = ["image", "sprite", "map", "mesh", "font", "clip"];

fn image() -> Image {
    Image {
        width: 16,
        height: 16,
        rgba: vec![255; 16 * 16 * 4],
    }
}

fn run(frames: u32) -> Sprite {
    Sprite {
        image: "sheet".into(),
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        frames,
        pivot_x: 0,
        pivot_y: 0,
        units_per_pixel: 1.0,
    }
}

fn sprites(names: &[(&str, u32)]) -> Result<Items, AssetError> {
    let mut library = Library::new();
    library.image("sheet", image());
    for (id, frames) in names {
        library.sprite(id, run(*frames));
    }
    library.finish()
}

fn frames(items: &Items, id: &str) -> Option<u32> {
    items.sprite(id).map(|sprite| sprite.frames)
}

fn one_of_each_kind_except(missing: Option<&str>) -> Result<Items, AssetError> {
    let mut library = Library::new();
    library.image("sheet", image());
    for kind in KINDS.into_iter().filter(|kind| Some(*kind) != missing) {
        match kind {
            "image" => library.image("one", image()),
            "sprite" => library.sprite("one", run(1)),
            "map" => library.map(
                "one",
                Map {
                    image: "sheet".into(),
                    tile: 1,
                    columns: 1,
                    rows: 1,
                    cells: vec![1],
                    units_per_pixel: 1.0,
                },
            ),
            "mesh" => library.mesh(
                "one",
                Mesh {
                    image: None,
                    vertices: vec![Vertex {
                        position: [0.0; 3],
                        normal: [0.0, 0.0, 1.0],
                        uv: [0.0; 2],
                        color: 0xFFFF_FFFF,
                    }],
                    indices: vec![0; 3],
                },
            ),
            "font" => library.font(
                "one",
                Font {
                    image: "sheet".into(),
                    cell_width: 1,
                    cell_height: 1,
                    columns: 16,
                },
            ),
            _ => library.clip(
                "one",
                Clip {
                    rate: 8_000,
                    channels: 1,
                    samples: vec![0],
                },
            ),
        };
    }
    library.finish()
}

#[test]
fn a_revision_that_loses_an_item_is_not_published() -> Result<(), AssetError> {
    let (content, mut publisher) = share(sprites(&[("hero", 1), ("tree", 1)])?);
    let without_hero = sprites(&[("tree", 1)])?;
    assert_eq!(
        publisher.publish(without_hero).map_err(|e| e.id),
        Err("hero".into())
    );
    assert_eq!(frames(&content.read(), "hero"), Some(1));
    Ok(())
}

#[test]
fn a_sprite_with_fewer_frames_is_not_published() -> Result<(), AssetError> {
    let (content, mut publisher) = share(sprites(&[("hero", 3)])?);
    assert_eq!(
        publisher.publish(sprites(&[("hero", 2)])?),
        Err(Removed {
            kind: "sprite frame",
            id: "hero".into()
        })
    );
    assert_eq!(frames(&content.read(), "hero"), Some(3));
    for enough in [3, 4] {
        assert_eq!(publisher.publish(sprites(&[("hero", enough)])?), Ok(()));
        assert_eq!(frames(&content.read(), "hero"), Some(enough));
    }
    Ok(())
}

#[test]
fn added_items_are_published() -> Result<(), AssetError> {
    let (content, mut publisher) = share(sprites(&[("hero", 1)])?);
    let copy = content;
    assert_eq!(
        publisher.publish(sprites(&[("hero", 1), ("tree", 2)])?),
        Ok(())
    );
    assert_eq!(frames(&content.read(), "tree"), Some(2));
    assert_eq!(frames(&copy.read(), "tree"), Some(2));
    Ok(())
}

#[test]
fn a_reader_that_holds_the_old_items_keeps_them() -> Result<(), AssetError> {
    let (content, mut publisher) = share(sprites(&[("hero", 1)])?);
    let held = content.read();
    assert_eq!(publisher.publish(sprites(&[("hero", 2)])?), Ok(()));
    assert_eq!(frames(&held, "hero"), Some(1));
    assert_eq!(frames(&content.read(), "hero"), Some(2));
    Ok(())
}

#[test]
fn replaced_items_leave_memory_with_their_last_reader() -> Result<(), AssetError> {
    let (content, mut publisher) = share(sprites(&[("hero", 1)])?);
    let held = content.read();
    let old = Arc::downgrade(&held);
    assert_eq!(publisher.publish(sprites(&[("hero", 1)])?), Ok(()));
    assert_eq!(old.strong_count(), 1);
    drop(held);
    assert_eq!(old.strong_count(), 0);
    Ok(())
}

#[test]
fn an_item_of_any_kind_must_stay() -> Result<(), AssetError> {
    for kind in KINDS {
        let (_, mut publisher) = share(one_of_each_kind_except(None)?);
        assert_eq!(
            publisher.publish(one_of_each_kind_except(Some(kind))?),
            Err(Removed {
                kind,
                id: "one".into()
            })
        );
        assert_eq!(publisher.publish(one_of_each_kind_except(None)?), Ok(()));
    }
    Ok(())
}
