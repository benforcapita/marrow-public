//! A library is checked once, when it is finished, so nothing that reads it
//! later can meet broken content.

use eng_assets::{AssetError, Font, Image, Items, Library, Map, Mesh, Sprite, Vertex, share};

type Checked = Result<(), AssetError>;
type Change = Box<dyn FnOnce(&mut Library)>;
type Repeat = (&'static str, fn(&mut Library));

fn done(_: &mut Library) {}

fn image(width: u32, height: u32) -> Image {
    Image {
        width,
        height,
        rgba: vec![255; width as usize * height as usize * 4],
    }
}

fn sprite() -> Sprite {
    Sprite {
        image: "sheet".into(),
        x: 8,
        y: 16,
        width: 16,
        height: 16,
        frames: 3,
        pivot_x: 8,
        pivot_y: 16,
        units_per_pixel: 0.0625,
    }
}

fn map() -> Map {
    Map {
        image: "sheet".into(),
        tile: 16,
        columns: 3,
        rows: 2,
        cells: vec![0, 1, 8, 16, 0, 2],
        units_per_pixel: 1.0,
    }
}

fn vertex(x: f32) -> Vertex {
    Vertex {
        position: [x, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
        uv: [0.0, 1.0],
        color: 0xFFFF_FFFF,
    }
}

fn mesh() -> Mesh {
    Mesh {
        image: Some("sheet".into()),
        vertices: vec![vertex(0.0), vertex(1.0), vertex(2.0)],
        indices: vec![0, 1, 2],
    }
}

/// 95 characters in 16 columns need 6 rows: 64x48 pixels of 4x8 cells.
fn font() -> Font {
    Font {
        image: "sheet".into(),
        cell_width: 4,
        cell_height: 8,
        columns: 16,
    }
}

/// A complete library after `change`, which may break one thing.
fn library(change: impl FnOnce(&mut Library)) -> Result<Items, AssetError> {
    let mut library = Library::new();
    library.image("sheet", image(64, 64));
    change(&mut library);
    library.finish()
}

fn rejected(change: impl FnOnce(&mut Library)) -> Option<(&'static str, String)> {
    let error = library(change).err()?;
    assert!(!error.hint.is_empty());
    Some((error.code, error.message))
}

#[test]
fn a_complete_library_returns_each_item_and_can_be_shared() -> Checked {
    let (content, _) = share(library(|library| {
        library
            .sprite("hero/run", sprite())
            .map("level1", map())
            .mesh("crate", mesh())
            .font("small", font());
    })?);
    let copy = content.read();
    assert_eq!(copy.image("sheet").map(|image| image.width), Some(64));
    assert_eq!(copy.sprite("hero/run"), Some(&sprite()));
    assert_eq!(copy.map("level1"), Some(&map()));
    assert_eq!(copy.mesh("crate"), Some(&mesh()));
    assert_eq!(copy.font("small"), Some(&font()));
    assert_eq!(copy.sprite("hero/walk"), None);
    // An ID belongs to one type only.
    assert_eq!(copy.map("hero/run"), None);
    fn shared<T: Copy + Send + Sync + 'static>(_: T) {}
    shared(content);
    Ok(())
}

#[test]
fn one_id_may_name_items_of_different_types() -> Checked {
    library(|library| {
        library.sprite("sheet", sprite()).map("sheet", map());
    })
    .map(drop)
}

#[test]
fn a_repeated_id_is_refused() {
    let twice: [Repeat; 5] = [
        ("image", |library| done(library.image("sheet", image(1, 1)))),
        ("sprite", |library| {
            library.sprite("a", sprite()).sprite("a", sprite());
        }),
        ("map", |library| {
            done(library.map("a", map()).map("a", map()))
        }),
        ("mesh", |library| {
            library.mesh("a", mesh()).mesh("a", mesh());
        }),
        ("font", |library| {
            library.font("a", font()).font("a", font());
        }),
    ];
    for (kind, change) in twice {
        let (code, message) = rejected(change).unwrap_or_default();
        assert_eq!(code, "asset.duplicate_id", "{kind}");
        assert!(message.contains(kind), "{message}");
    }
}

#[test]
fn an_item_that_names_a_missing_image_is_refused() {
    let lost = || "nowhere".to_string();
    let cases: [(&str, Change); 4] = [
        (
            "sprite",
            Box::new(move |library| {
                let image = lost();
                library.sprite("a", Sprite { image, ..sprite() });
            }),
        ),
        (
            "map",
            Box::new(move |library| {
                let image = lost();
                library.map("a", Map { image, ..map() });
            }),
        ),
        (
            "mesh",
            Box::new(move |library| {
                let image = Some(lost());
                library.mesh("a", Mesh { image, ..mesh() });
            }),
        ),
        (
            "font",
            Box::new(move |library| {
                let image = lost();
                library.font("a", Font { image, ..font() });
            }),
        ),
    ];
    for (kind, change) in cases {
        let (code, message) = rejected(change).unwrap_or_default();
        assert_eq!(code, "asset.missing_reference", "{kind}");
        assert!(
            message.contains("nowhere") && message.contains(kind),
            "{message}"
        );
    }
}

/// Each change is refused, and the nearest change that fits is not.
#[test]
fn data_that_does_not_fit_is_refused() -> Checked {
    let bad: Vec<(&str, Change)> = vec![
        ("no width", Box::new(|l| done(l.image("a", image(0, 4))))),
        ("no height", Box::new(|l| done(l.image("a", image(4, 0))))),
        ("too wide", Box::new(|l| done(l.image("a", image(4097, 1))))),
        ("too high", Box::new(|l| done(l.image("a", image(1, 4097))))),
        (
            "bytes missing",
            Box::new(|l| {
                let rgba = vec![0; 15];
                l.image(
                    "a",
                    Image {
                        width: 2,
                        height: 2,
                        rgba,
                    },
                );
            }),
        ),
        (
            "last frame outside",
            Box::new(|l| done(l.sprite("a", Sprite { x: 17, ..sprite() }))),
        ),
        (
            "below the image",
            Box::new(|l| done(l.sprite("a", Sprite { y: 49, ..sprite() }))),
        ),
        (
            "no frames",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        frames: 0,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "no size",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        width: 0,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "wraps around",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        x: u32::MAX,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "scale zero",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        units_per_pixel: 0.0,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "scale not a number",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        units_per_pixel: f32::NAN,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "cell missing",
            Box::new(|l| {
                done(l.map(
                    "a",
                    Map {
                        cells: vec![0; 5],
                        ..map()
                    },
                ))
            }),
        ),
        (
            "no such tile",
            Box::new(|l| {
                done(l.map(
                    "a",
                    Map {
                        cells: vec![0, 0, 0, 0, 0, 17],
                        ..map()
                    },
                ))
            }),
        ),
        (
            "no tile size",
            Box::new(|l| done(l.map("a", Map { tile: 0, ..map() }))),
        ),
        (
            "empty map",
            Box::new(|l| {
                done(l.map(
                    "a",
                    Map {
                        columns: 0,
                        cells: vec![],
                        ..map()
                    },
                ))
            }),
        ),
        (
            "no such vertex",
            Box::new(|l| {
                done(l.mesh(
                    "a",
                    Mesh {
                        indices: vec![0, 1, 3],
                        ..mesh()
                    },
                ))
            }),
        ),
        (
            "half a triangle",
            Box::new(|l| {
                done(l.mesh(
                    "a",
                    Mesh {
                        indices: vec![0, 1],
                        ..mesh()
                    },
                ))
            }),
        ),
        (
            "no triangle",
            Box::new(|l| {
                done(l.mesh(
                    "a",
                    Mesh {
                        indices: vec![],
                        ..mesh()
                    },
                ))
            }),
        ),
        (
            "vertex not finite",
            Box::new(|l| {
                let vertices = vec![vertex(f32::INFINITY), vertex(1.0), vertex(2.0)];
                l.mesh("a", Mesh { vertices, ..mesh() });
            }),
        ),
        (
            "font too small",
            Box::new(|l| {
                done(l.font(
                    "a",
                    Font {
                        cell_height: 11,
                        ..font()
                    },
                ))
            }),
        ),
        (
            "font too wide",
            Box::new(|l| {
                done(l.font(
                    "a",
                    Font {
                        cell_width: 5,
                        ..font()
                    },
                ))
            }),
        ),
        (
            "no columns",
            Box::new(|l| {
                done(l.font(
                    "a",
                    Font {
                        columns: 0,
                        ..font()
                    },
                ))
            }),
        ),
    ];
    for (name, change) in bad {
        let code = rejected(change).map(|(code, _)| code);
        assert_eq!(code, Some("asset.invalid_data"), "{name}");
    }
    library(|library| {
        library
            .image("widest", image(4096, 1))
            .sprite(
                "edge",
                Sprite {
                    x: 16,
                    y: 48,
                    ..sprite()
                },
            )
            .map(
                "last tile",
                Map {
                    cells: vec![16; 6],
                    ..map()
                },
            )
            .font(
                "exact",
                Font {
                    cell_height: 10,
                    ..font()
                },
            );
    })
    .map(drop)
}

/// Each size on its own: one that is zero must not hide behind the others.
#[test]
fn no_size_may_be_zero() {
    let cases: Vec<(&str, Change)> = vec![
        (
            "sprite height",
            Box::new(|l| {
                done(l.sprite(
                    "a",
                    Sprite {
                        height: 0,
                        ..sprite()
                    },
                ))
            }),
        ),
        (
            "map rows",
            Box::new(|l| {
                done(l.map(
                    "a",
                    Map {
                        rows: 0,
                        cells: vec![],
                        ..map()
                    },
                ))
            }),
        ),
        (
            "cell width",
            Box::new(|l| {
                done(l.font(
                    "a",
                    Font {
                        cell_width: 0,
                        ..font()
                    },
                ))
            }),
        ),
        (
            "cell height",
            Box::new(|l| {
                done(l.font(
                    "a",
                    Font {
                        cell_height: 0,
                        ..font()
                    },
                ))
            }),
        ),
    ];
    for (name, change) in cases {
        assert_eq!(
            rejected(change).map(|(code, _)| code),
            Some("asset.invalid_data"),
            "{name}"
        );
    }
}

#[test]
fn a_font_needs_the_cell_of_its_last_character() -> Checked {
    // 95 characters in 19 columns are exactly 5 rows.
    let exact = |height| Font {
        cell_width: 3,
        cell_height: height,
        columns: 19,
        image: "sheet".into(),
    };
    library(|library| done(library.font("a", exact(12))))?;
    assert!(rejected(|library| done(library.font("a", exact(13)))).is_some());
    // In 47 columns only the last character needs a third row.
    let last = |height| Font {
        cell_width: 1,
        cell_height: height,
        columns: 47,
        image: "sheet".into(),
    };
    library(|library| done(library.font("a", last(21))))?;
    assert!(rejected(|library| done(library.font("a", last(22)))).is_some());
    Ok(())
}

#[test]
fn an_error_says_what_and_how_to_fix_it() {
    let shown = library(|library| done(library.image("a", image(0, 1))))
        .err()
        .map(|error| error.to_string());
    let shown = shown.unwrap_or_default();
    for part in ["asset.invalid_data", "\"a\"", "Hint: "] {
        assert!(shown.contains(part), "{shown}");
    }
}

#[test]
fn a_map_and_a_sprite_need_a_size_in_a_3d_world() -> Checked {
    for units_per_pixel in [0.0, -1.0, 1000.1, f32::NAN, f32::INFINITY] {
        let code = rejected(|library| {
            let map = Map {
                units_per_pixel,
                ..map()
            };
            done(library.map("a", map));
        });
        assert_eq!(
            code.map(|(code, _)| code),
            Some("asset.invalid_data"),
            "{units_per_pixel}"
        );
        let code = rejected(|library| {
            let sprite = Sprite {
                units_per_pixel,
                ..sprite()
            };
            done(library.sprite("a", sprite));
        });
        assert_eq!(
            code.map(|(code, _)| code),
            Some("asset.invalid_data"),
            "{units_per_pixel}"
        );
    }
    let units_per_pixel = 1000.0;
    library(|library| {
        library
            .map(
                "big",
                Map {
                    units_per_pixel,
                    ..map()
                },
            )
            .sprite(
                "big",
                Sprite {
                    units_per_pixel,
                    ..sprite()
                },
            );
    })
    .map(drop)
}

/// More would not fit into one buffer of a graphics device.
#[test]
fn a_map_and_a_mesh_have_a_largest_size() -> Checked {
    let map = |columns, rows| Map {
        columns,
        rows,
        cells: vec![0; columns as usize * rows as usize],
        ..map()
    };
    let mesh = |triangles: usize| Mesh {
        indices: vec![0; triangles * 3],
        ..mesh()
    };
    library(|library| {
        library
            .map("full", map(1000, 1000))
            .mesh("full", mesh(1_000_000));
    })?;
    let (code, message) =
        rejected(|library| done(library.map("a", map(1001, 1000)))).unwrap_or_default();
    assert_eq!(code, "asset.invalid_data");
    assert!(message.contains("1,000,000 cells"), "{message}");
    let (code, message) =
        rejected(|library| done(library.mesh("a", mesh(1_000_001)))).unwrap_or_default();
    assert_eq!(code, "asset.invalid_data");
    assert!(message.contains("1,000,000 triangles"), "{message}");
    Ok(())
}

#[test]
fn a_vertex_has_a_near_place_and_a_normal_of_length_1() -> Checked {
    let one = |place: f32, normal: [f32; 3]| {
        let first = Vertex {
            position: [0.0, place, 0.0],
            normal,
            ..vertex(0.0)
        };
        Mesh {
            vertices: vec![first, vertex(1.0), vertex(2.0)],
            ..mesh()
        }
    };
    let up = [0.0, 1.0, 0.0];
    for (place, normal, problem) in [
        (1_000_001.0, up, "1,000,000 units"),
        (-1e38, up, "1,000,000 units"),
        (0.0, [0.0; 3], "normal"),
        (0.0, [0.0, 2.0, 0.0], "normal"),
        (0.0, [1.0, 1.0, 0.0], "normal"),
    ] {
        let (code, message) =
            rejected(|library| done(library.mesh("a", one(place, normal)))).unwrap_or_default();
        assert_eq!(code, "asset.invalid_data", "{place} {normal:?}");
        assert!(message.contains(problem), "{message}");
    }
    let slanted = [0.577_35, 0.577_35, -0.577_35];
    library(|library| {
        library
            .mesh("far", one(-1_000_000.0, up))
            .mesh("slanted", one(0.0, slanted));
    })
    .map(drop)
}
