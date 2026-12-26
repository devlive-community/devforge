use std::path::Path;
use std::time::Instant;

use super::*;
use crate::{programs, project};

/// With the .NET of this computer, when there is one.
#[test]
fn what_dotnet_brings_is_read_from_its_assemblies() {
    let root = programs::dotnet("")
        .ok()
        .and_then(|dotnet| programs::newest(&dotnet));
    let Some((_, root)) = root else {
        return;
    };
    let began = Instant::now();
    let paths = project::assemblies(&root, None);
    let files: Vec<File> = paths
        .iter()
        .filter_map(|path| read(path, &std::fs::read(path).expect("bytes")))
        .collect();
    let count: usize = files.iter().map(|file| file.decls.len()).sum();
    println!(
        "{} files, {count} declarations in {:?}",
        files.len(),
        began.elapsed()
    );
    let find = |full: &str| {
        let of = |file: &'_ File| {
            file.decls
                .iter()
                .position(|d| d.full == full && d.kind.is_type())
        };
        files
            .iter()
            .find_map(|file| Some((file, of(file)?)))
            .expect("the type")
    };
    let header = |full: &str, name: &str| {
        let (file, at) = find(full);
        let of = |d: &&Decl| d.parent == Some(at) && file.name(d) == name;
        let decl = file.decls.iter().find(of).expect("the member");
        (decl.span.of(&file.text).to_string(), decl.clone())
    };
    let (text, decl) = header("System.Collections.Generic.List", "Find");
    assert_eq!(text, "T Find(Predicate<T> match)");
    assert_eq!(decl.ty.as_deref(), Some("T"));
    let (text, decl) = header("System.Linq.Enumerable", "Where");
    assert_eq!(
        text,
        "static IEnumerable<TSource> Where<TSource>(this IEnumerable<TSource> source, \
         Func<TSource, bool> predicate)"
    );
    let each = "global::System.Collections.Generic.IEnumerable<TSource>";
    assert_eq!(decl.extends.as_deref(), Some(each));
    assert_eq!((decl.ty.as_deref(), decl.params.len()), (Some(each), 1));
    assert_eq!(header("System.DateTime", "Now").0, "DateTime Now { get; }");
    assert_eq!(header("System.DayOfWeek", "Monday").1.kind, Kind::Case);
    assert_eq!(header("System.Int32", "MaxValue").1.kind, Kind::Constant);
    let (file, list) = find("System.Collections.Generic.List");
    assert_eq!(file.decls[list].generics, ["T"]);
    assert!(
        file.decls[list]
            .bases
            .iter()
            .any(|b| b.ends_with("IList<T>"))
    );
}

#[test]
fn what_is_no_assembly_is_not_read() {
    for bytes in [&b""[..], b"MZ", &[0; 200], &[0xff; 4096]] {
        assert!(read(Path::new("a.dll"), bytes).is_none());
    }
}
