use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use std::ffi::OsStr;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

use plist::Dictionary;

use super::*;
use crate::contents::entries;
use crate::dress::{GUARD, GUARD_NAME, LEFT_OUT};
use crate::identity::Original;
use crate::program::tests::program;

/// Signs like macOS as far as these tests go: a signature is a file beside the code with a number that changes with
/// every byte inside. It also keeps the records that a copy has, by the code of its program.
#[derive(Default)]
struct StandIn {
    /// Fails at this call, as if the launcher had been killed there.
    dies_at: Cell<Option<usize>>,
    calls: Cell<usize>,
    records: RefCell<BTreeMap<String, String>>,
    signed: RefCell<Vec<PathBuf>>,
    cannot_hand_over: Cell<bool>,
    /// The copy's program runs from this call on.
    runs_from: Cell<Option<usize>>,
    refuses: Cell<bool>,
}

fn sum(path: &Path) -> u64 {
    let mut files = Vec::new();
    list(path, &mut files);
    files.sort();
    let mut sum = 7_u64;
    for file in files {
        // The place of the bundle does not count, as with a real signature.
        let name = file
            .strip_prefix(path)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        for byte in name
            .into_bytes()
            .into_iter()
            .chain(fs::read(&file).unwrap())
        {
            sum = sum.wrapping_mul(31).wrapping_add(byte.into());
        }
    }
    sum
}

fn list(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for (path, _) in entries(path).unwrap() {
            list(&path, files);
        }
    } else if path.extension() != Some(OsStr::new("signature")) {
        files.push(path.to_owned());
    }
}

/// Beside a file, and inside a bundle.
fn signature(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("bundle.signature")
    } else {
        path.with_added_extension("signature")
    }
}

impl StandIn {
    fn call(&self) -> Result<(), ToolError> {
        self.calls.set(self.calls.get() + 1);
        if self.dies_at.get() == Some(self.calls.get()) {
            return Err(ToolError::Endless("killed here".into()));
        }
        Ok(())
    }
}

impl Tools for &StandIn {
    fn verify(&self, app: &Path, _: Option<&str>) -> Result<(), ToolError> {
        self.call()?;
        let signed = fs::read_to_string(signature(app)).unwrap_or_default();
        if signed == sum(app).to_string() {
            Ok(())
        } else {
            Err(ToolError::Failed {
                tool: "codesign".into(),
                message: "a sealed resource is missing or invalid".into(),
            })
        }
    }

    fn entitlements(&self, _: &Path) -> Result<Dictionary, ToolError> {
        self.call()?;
        Ok(Dictionary::new())
    }

    fn sign(&self, code: &Path, entitlements: Option<&Path>) -> Result<(), ToolError> {
        self.call()?;
        assert_eq!(
            entitlements.is_some(),
            !code.ends_with(GUARD)
                && !code.ends_with("lib.dylib")
                && !code.ends_with("Web.framework")
        );
        fs::write(signature(code), sum(code).to_string()).unwrap();
        self.signed.borrow_mut().push(code.to_owned());
        Ok(())
    }

    fn code(&self, program: &Path) -> Result<String, ToolError> {
        self.call()?;
        let app = program.ancestors().nth(3).unwrap();
        Ok(sum(app).to_string())
    }

    fn is_running(&self, _: &Path) -> bool {
        let runs_from = self.runs_from.get();
        runs_from.is_some_and(|call| self.calls.get() >= call)
    }

    fn try_out(&self, program: &Path) -> Result<(), ToolError> {
        self.call()?;
        if self.refuses.get() {
            return Err(ToolError::Failed {
                tool: program.to_owned(),
                message: "the reason of the guard".into(),
            });
        }
        Ok(())
    }

    fn hand_over(&self, old: &Path, new: &Path) -> Result<(), ToolError> {
        self.call()?;
        if self.cannot_hand_over.get() {
            return Err(ToolError::Endless(old.to_owned()));
        }
        let (old, new) = (self.code(old)?, self.code(new)?);
        let mut records = self.records.borrow_mut();
        if let Some(record) = records.get(&old).cloned() {
            records.insert(new, record);
        }
        Ok(())
    }

    fn forget(&self, program: &Path) -> Result<(), ToolError> {
        self.call()?;
        let code = self.code(program)?;
        self.records.borrow_mut().remove(&code);
        Ok(())
    }
}

const STAND_IN: Original<'static> = Original {
    identifier: "dev.lyracord.test.regular",
    name: "Standin",
    signer: None,
};

struct Place {
    folder: tempfile::TempDir,
    paths: Paths,
    tools: StandIn,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        fs::create_dir(&data).unwrap();
        let place = Self {
            paths: Paths {
                config: data.clone(),
                data,
            },
            folder,
            tools: StandIn::default(),
        };
        place.guard("one");
        for version in ["1", "2"] {
            place.build(version);
        }
        place
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn guard(&self, mark: &str) {
        fs::write(self.path("guard"), format!("x{PREFIX}{mark};y")).unwrap();
    }

    fn build(&self, version: &str) {
        let app = self.path(version).join("Standin.app");
        let info = |id: &str, program: &str| {
            format!(
                "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string>\
                 <key>CFBundleName</key><string>Standin</string>\
                 <key>CFBundleExecutable</key><string>{program}</string></dict></plist>"
            )
        };
        let helper = "Contents/Frameworks/Standin Helper.app/Contents";
        for (name, content) in [
            (
                "Contents/Info.plist",
                info("dev.lyracord.test.regular", "Standin").into_bytes(),
            ),
            ("Contents/MacOS/Standin", program(24)),
            (
                &format!("{helper}/Info.plist"),
                info("dev.lyracord.test.regular.helper", "Standin Helper").into_bytes(),
            ),
            (&format!("{helper}/MacOS/Standin Helper"), program(24)),
            (
                "Contents/Frameworks/Web.framework/Resources/Info.plist",
                info("org.web", "Web").into_bytes(),
            ),
            ("Contents/Frameworks/Web.framework/Web", program(24)),
            (
                "Contents/Frameworks/Web.framework/Libraries/lib.dylib",
                program(24),
            ),
            ("Contents/_CodeSignature/CodeResources", b"x".to_vec()),
            ("Contents/embedded.provisionprofile", b"x".to_vec()),
            ("Contents/Resources/version", version.as_bytes().to_vec()),
        ] {
            let path = app.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            // As an unpacked package may have them.
            fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
        }
        fs::write(signature(&app), sum(&app).to_string()).unwrap();
    }

    fn ready(&self, version: &str) -> Result<Copy, CopyError> {
        Copies {
            paths: &self.paths,
            guard: &self.path("guard"),
            tools: &self.tools,
        }
        .ready(&Source {
            app: &self.path(version).join("Standin.app"),
            version: version.to_owned(),
            package: format!("package {version}"),
            original: STAND_IN,
        })
    }

    /// The version whose copy is in place, if that copy is whole.
    fn current(&self) -> Option<String> {
        let folder = self.paths.copy();
        let record = CopyRecord::read(&folder)?;
        let app = folder.join(APP);
        assert_eq!(
            fs::read_to_string(app.join("Contents/Resources/version")).unwrap(),
            record.version
        );
        assert_eq!(record.code, sum(&app).to_string());
        Some(record.version)
    }

    fn sign_in(&self, copy: &Copy) {
        let code = sum(&copy.app).to_string();
        self.tools
            .records
            .borrow_mut()
            .insert(code, "secret".into());
    }

    /// Whether the copy in place has the sign-in, and nothing else has one.
    fn is_signed_in(&self) -> bool {
        let code = sum(&self.paths.copy().join(APP)).to_string();
        let records = self.tools.records.borrow();
        records.len() == 1 && records.contains_key(&code)
    }
}

#[test]
fn the_copy_has_its_own_identity_and_the_build_stays_as_it_was() {
    let place = Place::new();
    let before = sum(&place.path("1"));
    let copy = place.ready("1").unwrap();
    assert!(copy.lost_sign_in.is_none());
    assert_eq!(copy.program, place.paths.copy().join(APP).join(PROGRAM));
    let info: Dictionary = plist::from_file(copy.app.join("Contents/Info.plist")).unwrap();
    let id = info.get("CFBundleIdentifier").and_then(|id| id.as_string());
    assert_eq!(id, Some("dev.lyracord.phoenix"));
    for name in LEFT_OUT {
        assert!(!copy.app.join(name).exists(), "{name}");
    }
    assert!(!copy.app.join("Contents/_CodeSignature").exists());
    assert!(copy.app.join(GUARD).is_file());
    let program = fs::read(&copy.program).unwrap();
    let name = GUARD_NAME.as_bytes();
    assert!(program.windows(name.len()).any(|part| part == name));
    // macOS files a crash under this name, and the regular client's are filed under its own.
    let programs = entries(&copy.app.join("Contents/MacOS")).unwrap();
    let programs = programs
        .iter()
        .filter(|(path, _)| path.extension().is_none());
    let programs: Vec<_> = programs.map(|(path, _)| path.clone()).collect();
    assert_eq!(programs, [copy.app.join("Contents/MacOS/Lyracord Phoenix")]);
    let name = info
        .get("CFBundleExecutable")
        .and_then(|name| name.as_string());
    assert_eq!(name, Some("Lyracord Phoenix"));
    let mode = fs::metadata(&copy.program).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "as the build has it, but writable");
    assert!(place.paths.copy_home().is_dir());
    assert!(!place.path("data/client.new").exists());
    assert_eq!(sum(&place.path("1")), before);
}

#[test]
fn what_is_inside_is_signed_first() {
    let place = Place::new();
    place.ready("1").unwrap();
    let signed = place.tools.signed.borrow();
    let position = |end: &str| {
        let found: Vec<_> = (0..signed.len())
            .filter(|at| signed[*at].ends_with(end))
            .collect();
        assert_eq!(found.len(), 1, "{end} is signed once: {signed:?}");
        found[0]
    };
    let library = position("Web.framework/Libraries/lib.dylib");
    assert!(library < position("Web.framework"));
    assert!(position("liblyracordguard.dylib") < position(APP));
    assert!(position("Standin Helper.app") < position(APP));
    assert_eq!(position(APP), signed.len() - 1);
    assert_eq!(signed.len(), 5);
}

#[test]
fn a_copy_is_made_again_only_for_another_build_or_guard() {
    let place = Place::new();
    let made = |version| {
        place.tools.signed.borrow_mut().clear();
        place.ready(version).unwrap();
        !place.tools.signed.borrow().is_empty()
    };
    assert!(made("1"));
    assert!(!made("1"));
    assert!(made("2"));
    assert!(!made("2"));
    place.guard("two");
    assert!(made("2"));
    assert!(!made("2"));
}

#[test]
fn a_changed_copy_is_not_started() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    let resource = copy.app.join("Contents/Resources/version");
    fs::write(&resource, "x").unwrap();
    let error = place.ready("1").unwrap_err();
    assert!(matches!(error, CopyError::Changed { .. }), "{error}");
    fs::write(&resource, "1").unwrap();
    place.ready("1").unwrap();

    fs::hard_link(&copy.program, place.path("link")).unwrap();
    let error = place.ready("1").unwrap_err();
    assert!(matches!(error, CopyError::Replaced(_)), "{error}");
    fs::remove_file(place.path("link")).unwrap();
    fs::set_permissions(&copy.program, Permissions::from_mode(0o500)).unwrap();
    let error = place.ready("1").unwrap_err();
    assert!(matches!(error, CopyError::Replaced(_)), "{error}");
}

#[test]
fn a_changed_build_makes_no_copy() {
    let place = Place::new();
    place.ready("1").unwrap();
    let resource = place.path("2/Standin.app/Contents/Resources/version");
    fs::set_permissions(&resource, Permissions::from_mode(0o600)).unwrap();
    fs::write(resource, "3").unwrap();
    let error = place.ready("2").unwrap_err();
    assert!(matches!(error, CopyError::Source(_)), "{error}");
    assert_eq!(place.current().as_deref(), Some("1"));
}

#[test]
fn the_sign_in_follows_to_the_new_copy() {
    let place = Place::new();
    place.sign_in(&place.ready("1").unwrap());
    assert!(place.ready("2").unwrap().lost_sign_in.is_none());
    assert!(place.is_signed_in());
}

#[test]
fn without_a_hand_over_the_new_copy_starts_and_says_so() {
    let place = Place::new();
    place.sign_in(&place.ready("1").unwrap());
    place.tools.cannot_hand_over.set(true);
    assert!(place.ready("2").unwrap().lost_sign_in.is_some());
    assert_eq!(place.current().as_deref(), Some("2"));
    assert!(place.tools.records.borrow().is_empty());
}

#[test]
fn a_changed_copy_gives_no_sign_in_away() {
    let place = Place::new();
    let copy = place.ready("1").unwrap();
    place.sign_in(&copy);
    fs::write(copy.app.join("Contents/Resources/version"), "x").unwrap();
    assert!(place.ready("2").unwrap().lost_sign_in.is_some());
    assert!(!place.is_signed_in());
}

#[test]
fn an_interruption_at_any_step_leaves_a_whole_copy_and_the_next_start_finishes() {
    let calls = {
        let place = Place::new();
        place.sign_in(&place.ready("1").unwrap());
        place.tools.calls.set(0);
        place.ready("2").unwrap();
        place.tools.calls.get()
    };
    assert!(calls > 15, "{calls}");
    for dies_at in 1..=calls {
        let place = Place::new();
        place.sign_in(&place.ready("1").unwrap());
        place.tools.calls.set(0);
        place.tools.dies_at.set(Some(dies_at));
        let result = place.ready("2");
        place.tools.dies_at.set(None);
        let current = place.current();
        assert!(current.is_some(), "call {dies_at}: {result:?}");
        if result.is_err() {
            assert_eq!(current.as_deref(), Some("1"), "call {dies_at}");
        }
        place.ready("2").unwrap();
        assert_eq!(place.current().as_deref(), Some("2"), "call {dies_at}");
        assert!(!place.path("data/client.new").exists(), "call {dies_at}");
        let is_known = matches!(&result, Ok(copy) if copy.lost_sign_in.is_some());
        assert!(
            place.is_signed_in() || is_known || place.tools.records.borrow().len() == 2,
            "call {dies_at}"
        );
    }
}

#[test]
fn a_running_copy_is_never_replaced() {
    let calls = {
        let place = Place::new();
        place.ready("1").unwrap();
        place.tools.calls.set(0);
        place.ready("2").unwrap();
        place.tools.calls.get()
    };
    // It can also start while the new one is being made. At the last calls the new one is in place.
    for runs_from in 0..calls - 4 {
        let place = Place::new();
        place.sign_in(&place.ready("1").unwrap());
        place.tools.calls.set(0);
        place.tools.runs_from.set(Some(runs_from));
        let error = place.ready("2").unwrap_err();
        assert!(matches!(error, CopyError::Running), "{runs_from}: {error}");
        assert_eq!(place.current().as_deref(), Some("1"), "{runs_from}");
        place.tools.runs_from.set(None);
        assert!(place.ready("2").unwrap().lost_sign_in.is_none());
        assert!(place.is_signed_in(), "{runs_from}");
    }
}

#[test]
fn the_same_code_from_another_package_keeps_its_sign_in() {
    let place = Place::new();
    place.sign_in(&place.ready("1").unwrap());
    let same = Source {
        app: &place.path("1").join("Standin.app"),
        version: "1".to_owned(),
        package: "another package".to_owned(),
        original: STAND_IN,
    };
    let copies = Copies {
        paths: &place.paths,
        guard: &place.path("guard"),
        tools: &place.tools,
    };
    assert!(copies.ready(&same).unwrap().lost_sign_in.is_none());
    assert!(place.is_signed_in());
    let record = CopyRecord::read(&place.paths.copy()).unwrap();
    assert_eq!(record.package, "another package");
    assert!(!place.path("data/client.new").exists());
}

#[test]
fn a_copy_that_refuses_to_start_says_why() {
    let place = Place::new();
    place.tools.refuses.set(true);
    for _ in 0..2 {
        let error = place.ready("1").unwrap_err();
        let CopyError::Refused(source) = error else {
            panic!("{error}");
        };
        assert!(source.to_string().contains("the reason of the guard"));
    }
}

#[test]
fn an_identifier_of_the_original_never_stays() {
    let place = Place::new();
    let info = "Contents/Frameworks/Standin Helper.app/Contents/Info.plist";
    let info = place.path("1/Standin.app").join(info);
    let text = fs::read_to_string(&info).unwrap();
    fs::set_permissions(&info, Permissions::from_mode(0o600)).unwrap();
    let other = "dev.lyracord.test.other";
    fs::write(
        &info,
        text.replace("dev.lyracord.test.regular.helper", other),
    )
    .unwrap();
    let app = place.path("1/Standin.app");
    fs::write(signature(&app), sum(&app).to_string()).unwrap();
    let error = place.ready("1").unwrap_err();
    assert!(
        matches!(&error, CopyError::Identifier(id) if id == other),
        "{error}"
    );
    assert!(place.tools.signed.borrow().is_empty());
}
