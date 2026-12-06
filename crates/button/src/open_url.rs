use crate::open_url_error::{OpenUrlRejection, failure};
use crate::{OpenUrlError, OpenUrlFailure, WidgetryButtonHeadless};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

mod file_uri;

#[derive(SceneComponent, Default, Clone)]
#[scene(WidgetryOpenUrlProps)]
#[require(WidgetryButtonHeadless)]
pub struct WidgetryOpenUrl;

#[derive(Default, Clone, Debug)]
pub struct WidgetryOpenUrlProps {
    pub url: String,
}

#[derive(Component, Clone, Reflect)]
#[component(immutable)]
#[reflect(Component)]
pub struct WidgetryOpenUrlState(String);

impl WidgetryOpenUrlState {
    pub fn url(&self) -> &str {
        &self.0
    }
}

#[derive(Resource)]
struct ShellOpener(fn(&str, Option<&str>) -> winsafe::SysResult<()>);

impl Default for ShellOpener {
    fn default() -> Self {
        Self(open_in_shell)
    }
}

fn open_in_shell(target: &str, verb: Option<&str>) -> winsafe::SysResult<()> {
    winsafe::ShellExecuteEx(&winsafe::SHELLEXECUTEINFO {
        mask: winsafe::co::SEE_MASK::FLAG_NO_UI | winsafe::co::SEE_MASK::NOASYNC,
        verb,
        file: target,
        show: winsafe::co::SW::SHOWNORMAL,
        ..default()
    })
}

enum OpenUrlTarget<'a> {
    Browser(&'a str),
    File { url: &'a str, path: String },
}

impl OpenUrlTarget<'_> {
    fn open(self, root: Entity, opener: &ShellOpener) -> Result<(), OpenUrlFailure> {
        match self {
            Self::Browser(url) => (opener.0)(url, Some("open")).map_err(|source| {
                failure(
                    OpenUrlError::OpenBrowser {
                        root,
                        url: url.to_owned(),
                        source,
                    },
                    "open_url.open_browser",
                )
            }),
            Self::File { url, path } => (opener.0)(&path, None).map_err(|source| {
                failure(
                    OpenUrlError::OpenFile {
                        root,
                        url: url.to_owned(),
                        path,
                        source,
                    },
                    "open_url.open_file",
                )
            }),
        }
    }
}

fn validate_url(root: Entity, raw: &str) -> Result<OpenUrlTarget<'_>, OpenUrlFailure> {
    parse_url_target(raw).map_err(|reason| {
        failure(
            OpenUrlError::InvalidUrl {
                root,
                url: raw.to_owned(),
                reason,
            },
            "open_url.validate_url",
        )
    })
}

fn parse_url_target(raw: &str) -> Result<OpenUrlTarget<'_>, OpenUrlRejection> {
    // The web parser repairs missing slashes and strips controls before validating.
    // Reject these inputs before passing the original web URL to the Shell.
    if raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) || raw.contains('\\') {
        return Err(OpenUrlRejection::UnsafeCharacters);
    }
    let Some((scheme, authority)) = raw.split_once("://") else {
        return Err(OpenUrlRejection::Incomplete);
    };
    if scheme.eq_ignore_ascii_case("file") {
        return Ok(OpenUrlTarget::File {
            url: raw,
            path: file_uri::local_path(authority)?,
        });
    }
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return Err(OpenUrlRejection::UnsupportedScheme);
    }
    if authority.is_empty() || authority.starts_with(['/', '?', '#']) {
        return Err(OpenUrlRejection::MissingHost);
    }
    let violation = std::cell::Cell::new(None);
    let check_syntax = |syntax| {
        if syntax != url::SyntaxViolation::EmbeddedCredentials {
            violation.set(Some(syntax));
        }
    };
    let parsed = url::Url::options()
        .syntax_violation_callback(Some(&check_syntax))
        .parse(raw)
        .map_err(OpenUrlRejection::Parse)?;
    if let Some(violation) = violation.get() {
        return Err(OpenUrlRejection::Syntax(violation));
    }
    if !parsed.has_host() {
        return Err(OpenUrlRejection::MissingHost);
    }
    Ok(OpenUrlTarget::Browser(raw))
}

fn missing(root: Entity, part: &'static str) -> OpenUrlFailure {
    failure(OpenUrlError::MissingPart { root, part }, "open_url.target")
}

impl WidgetryOpenUrl {
    pub fn supports_url(url: &str) -> bool {
        parse_url_target(url).is_ok()
    }

    pub fn url(world: &World, entity: Entity) -> Result<&str, OpenUrlFailure> {
        if world.get::<Self>(entity).is_none() {
            return Err(failure(
                OpenUrlError::InvalidTarget { root: entity },
                "open_url.target",
            ));
        }
        if world.get::<WidgetryButtonHeadless>(entity).is_none() {
            return Err(missing(entity, "WidgetryButtonHeadless"));
        }
        if world.get::<Node>(entity).is_none() {
            return Err(missing(entity, "Node"));
        }
        world
            .get::<WidgetryOpenUrlState>(entity)
            .map(|state| state.0.as_str())
            .ok_or_else(|| missing(entity, "WidgetryOpenUrlState"))
    }

    pub fn set_url_in_world(
        world: &mut World,
        entity: Entity,
        url: impl Into<String>,
    ) -> Result<bool, OpenUrlFailure> {
        let url = url.into();
        if Self::url(world, entity)? == url {
            return Ok(false);
        }
        validate_url(entity, &url)?;
        world.entity_mut(entity).insert(WidgetryOpenUrlState(url));
        Ok(true)
    }

    pub fn set_url(commands: &mut Commands, entity: Entity, url: impl Into<String>) {
        let url = url.into();
        commands.queue(move |world: &mut World| {
            Self::set_url_in_world(world, entity, url)
                .map(|_| ())
                .map_err(|error| error.into_bevy_error())
        });
    }

    fn scene(props: WidgetryOpenUrlProps) -> impl Scene {
        bsn! {
            template(move |context| {
                validate_url(context.entity.id(), &props.url).map_err(|error| error.into_bevy_error())?;
                Ok(WidgetryOpenUrlState(props.url.clone()))
            })
            on(activate)
        }
    }
}

fn activate(event: On<Activate>, mut commands: Commands) {
    let entity = event.entity;
    commands.queue(move |world: &mut World| -> Result {
        // Read eligibility and the URL at execution, after preceding queued updates or cancellation.
        if world.get::<WidgetryOpenUrl>(entity).is_none()
            || world.get::<InteractionDisabled>(entity).is_some()
        {
            return Ok(());
        }
        let url = WidgetryOpenUrl::url(world, entity).map_err(|error| error.into_bevy_error())?;
        let target = validate_url(entity, url).map_err(|error| error.into_bevy_error())?;
        let opener = world.get_resource::<ShellOpener>().ok_or_else(|| {
            failure(
                OpenUrlError::MissingResource {
                    root: entity,
                    resource: "ShellOpener",
                },
                "open_url.activate",
            )
            .into_bevy_error()
        })?;
        if let Err(error) = target.open(entity, opener) {
            error.record_handled("放弃本次系统打开请求", "请求已终止，不重试");
        }
        Ok(())
    });
}

pub(crate) fn install(app: &mut App) {
    app.init_resource::<ShellOpener>()
        .register_type::<WidgetryOpenUrlState>();
}

#[cfg(test)]
#[allow(clippy::disallowed_macros, clippy::unwrap_used)]
mod tests {
    use super::*;
    use bevy_widgetry_test_utils::{
        DiagnosticPhase, ErrorCapture, LogCapture, press, primary_click, release, scene_app,
    };
    use std::cell::RefCell;
    use std::error::Error;

    thread_local! {
        static REQUESTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn failing_browser(url: &str, verb: Option<&str>) -> winsafe::SysResult<()> {
        assert_eq!(verb, Some("open"));
        REQUESTS.with_borrow_mut(|requests| requests.push(url.to_owned()));
        Err(winsafe::co::ERROR::ACCESS_DENIED)
    }

    #[test]
    fn activation_requests_current_url_once_and_handles_native_failure_with_original_identity() {
        let logs = LogCapture::default();
        let errors = ErrorCapture::default();
        logs.run(|| {
            let mut app = scene_app();
            app.add_plugins(crate::WidgetryButtonPlugin);
            app.set_error_handler(ErrorCapture::handler());
            app.insert_resource(ShellOpener(failing_browser));
            let parent = app.world_mut().spawn_scene(bsn! { Node Children [@WidgetryOpenUrl { @url: {"https://www.baidu.com".to_owned()} }] }).unwrap().id();
            let root = app.world().get::<Children>(parent).unwrap()[0];
            app.update();
            REQUESTS.with_borrow_mut(Vec::clear);
            errors.run(|| {
            WidgetryOpenUrl::set_url_in_world(app.world_mut(), root, "https://www.google.com").unwrap();
            app.update();
            REQUESTS.with_borrow(|requests| assert!(requests.is_empty()));
            press(&mut app, root);
            app.world_mut().trigger(primary_click(root));
            release(&mut app, root);
            app.update();
            REQUESTS.with_borrow(|requests| assert_eq!(requests.as_slice(), ["https://www.google.com"]));
            app.world_mut().entity_mut(parent).insert(InteractionDisabled);
            app.world_mut().flush();
            press(&mut app, root);
            app.world_mut().trigger(primary_click(root));
            app.world_mut().trigger(Activate { entity: root });
            release(&mut app, root);
            app.update();
            REQUESTS.with_borrow(|requests| assert_eq!(requests.len(), 1));
            app.world_mut().entity_mut(parent).remove::<InteractionDisabled>();
            app.world_mut().flush();
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            REQUESTS.with_borrow(|requests| assert_eq!(requests.len(), 2));
            });
        });
        assert!(errors.take_records().is_empty());
        let records = logs.records();
        assert!(
            records
                .iter()
                .all(|record| record.level != bevy::log::Level::WARN)
        );
        let diagnostics: Vec<_> = records
            .iter()
            .filter(|record| record.phase().is_some())
            .collect();
        assert_eq!(diagnostics.len(), 4);
        let (pairs, _) = diagnostics.as_chunks::<2>();
        let mut errors = pairs.iter().map(|[source, handled]| {
            assert_eq!(source.phase(), Some(DiagnosticPhase::Source));
            assert_eq!(handled.phase(), Some(DiagnosticPhase::Handled));
            assert_eq!(source.fields["error_id"], handled.fields["error_id"]);
            assert!(handled.fields["action"].contains("放弃本次系统打开请求"));
            &source.fields["error_id"]
        });
        assert_ne!(errors.next().unwrap(), errors.next().unwrap());
    }

    fn successful_shell(target: &str, verb: Option<&str>) -> winsafe::SysResult<()> {
        assert_eq!(verb, target.starts_with("https://").then_some("open"));
        REQUESTS.with_borrow_mut(|requests| requests.push(target.to_owned()));
        Ok(())
    }

    #[test]
    fn file_open_failure_retains_uri_path_and_windows_error() {
        fn missing_file(path: &str, verb: Option<&str>) -> winsafe::SysResult<()> {
            assert_eq!(path, r"C:\Notes\中文 #1%20+[草稿].txt");
            assert_eq!(verb, None);
            Err(winsafe::co::ERROR::FILE_NOT_FOUND)
        }

        let raw = "file:///C:/Notes/%E4%B8%AD%E6%96%87%20%231%2520+[草稿].txt";
        let root = Entity::PLACEHOLDER;
        let error = validate_url(root, raw)
            .unwrap()
            .open(root, &ShellOpener(missing_file))
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            OpenUrlError::OpenFile { root: target, url, path, .. }
                if *target == root && url == raw && path == r"C:\Notes\中文 #1%20+[草稿].txt"
        ));
        assert_eq!(
            error.kind().source().unwrap().downcast_ref(),
            Some(&winsafe::co::ERROR::FILE_NOT_FOUND)
        );
    }

    #[test]
    fn successful_requests_and_queued_disabled_or_despawned_cancellations_are_silent() {
        let mut app = scene_app();
        app.add_plugins(crate::WidgetryButtonPlugin);
        app.insert_resource(ShellOpener(successful_shell));
        let root = app
            .world_mut()
            .spawn_scene(bsn! { @WidgetryOpenUrl { @url: {"https://example.com".to_owned()} } })
            .unwrap()
            .id();
        REQUESTS.with_borrow_mut(Vec::clear);
        let logs = LogCapture::default();
        logs.run(|| {
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            for uri in ["file:///C:/Notes/", "file:///C:/"] {
                WidgetryOpenUrl::set_url_in_world(app.world_mut(), root, uri).unwrap();
                app.world_mut().trigger(Activate { entity: root });
                app.world_mut().flush();
            }
            app.world_mut().commands().queue(move |world: &mut World| {
                world.entity_mut(root).insert(InteractionDisabled);
            });
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            app.world_mut().commands().queue(move |world: &mut World| {
                world.despawn(root);
            });
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            REQUESTS.with_borrow(|requests| {
                assert_eq!(
                    requests.as_slice(),
                    ["https://example.com", r"C:\Notes\", r"C:\"]
                );
            });
            assert!(logs.records().is_empty());
        });
    }

    #[test]
    fn real_mouse_and_keyboard_open_once_and_execution_reads_queued_url_updates() {
        use bevy::input_focus::InputFocus;
        use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId};
        use bevy::window::PrimaryWindow;
        use bevy_widgetry_test_utils::{
            add_keyboard_dispatch, picking_app, press_key, queue_pointer, spawn_picking_camera,
        };
        for custom in [false, true] {
            let mut app = picking_app();
            app.add_plugins(crate::WidgetryButtonPlugin);
            add_keyboard_dispatch(&mut app);
            app.insert_resource(ShellOpener(successful_shell));
            REQUESTS.with_borrow_mut(Vec::clear);
            let window = app
                .world_mut()
                .spawn((
                    Window {
                        resolution: (400, 400).into(),
                        ..default()
                    },
                    PrimaryWindow,
                ))
                .id();
            let camera = spawn_picking_camera(&mut app, window, UVec2::splat(400), 1.0);
            let parent = app.world_mut().spawn_scene(bsn! {
                Node template(move |_| Ok(UiTargetCamera(camera)))
                Children [
                    @{custom.then_some(bsn! { @WidgetryOpenUrl { @url: {"https://example.com".to_owned()} } })}
                    @{(!custom).then_some(bsn! { @crate::WidgetryLinkButton { @url: {"https://example.com".to_owned()} } })}
                    Node { width: px(180), height: px(50) }
                ]
            }).unwrap().id();
            let root = app.world().get::<Children>(parent).unwrap()[0];
            app.update();
            app.update();
            assert!(app.world().get::<bevy::ui_widgets::Button>(root).is_none());
            REQUESTS.with_borrow(|r| assert!(r.is_empty()));
            let location = Location {
                target: bevy::camera::RenderTarget::Window(bevy::window::WindowRef::Entity(window))
                    .normalize(None)
                    .unwrap(),
                position: Vec2::new(60.0, 25.0),
            };
            let click = |app: &mut App, button| {
                for action in [
                    PointerAction::Move { delta: Vec2::ONE },
                    PointerAction::Press(button),
                    PointerAction::Release(button),
                ] {
                    queue_pointer(app, PointerId::Mouse, location.clone(), action);
                    app.update();
                }
            };
            click(&mut app, PointerButton::Primary);
            assert_eq!(app.world().resource::<InputFocus>().get(), Some(root));
            click(&mut app, PointerButton::Secondary);
            REQUESTS.with_borrow(|r| assert_eq!(r.as_slice(), ["https://example.com"]));
            for key in [KeyCode::Enter, KeyCode::Space] {
                press_key(&mut app, window, key);
            }
            REQUESTS.with_borrow(|r| assert_eq!(r.len(), 3));
            WidgetryOpenUrl::set_url(
                &mut app.world_mut().commands(),
                root,
                "https://example.org/first",
            );
            WidgetryOpenUrl::set_url(
                &mut app.world_mut().commands(),
                root,
                "file://localhost/C:/Notes/中文%20%25.txt",
            );
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            REQUESTS.with_borrow(|r| {
                assert_eq!(r.len(), 4);
                assert_eq!(r.last().unwrap(), r"C:\Notes\中文 %.txt");
            });
            app.world_mut()
                .entity_mut(parent)
                .insert(InteractionDisabled);
            click(&mut app, PointerButton::Primary);
            press_key(&mut app, window, KeyCode::Enter);
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
            REQUESTS.with_borrow(|r| assert_eq!(r.len(), 4));
            app.world_mut()
                .entity_mut(parent)
                .remove::<InteractionDisabled>();
            click(&mut app, PointerButton::Primary);
            REQUESTS.with_borrow(|r| {
                assert_eq!(r.len(), 5);
                assert_eq!(r.last().unwrap(), r"C:\Notes\中文 %.txt");
            });
        }
    }

    #[test]
    fn missing_runtime_or_state_report_domain_errors_without_opening() {
        let mut app = scene_app();
        app.add_plugins(crate::WidgetryButtonPlugin);
        app.set_error_handler(ErrorCapture::handler());
        let root = app
            .world_mut()
            .spawn_scene(bsn! { @WidgetryOpenUrl { @url: {"https://example.com".to_owned()} } })
            .unwrap()
            .id();
        app.world_mut().remove_resource::<ShellOpener>();
        let errors = ErrorCapture::default();
        errors.run(|| {
            app.world_mut().trigger(Activate { entity: root });
            app.world_mut().flush();
        });
        let records = errors.take_records();
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].error.severity(),
            bevy::ecs::error::Severity::Error
        );
        let diagnostic = records[0]
            .error
            .downcast_ref::<bevy_widgetry_diagnostics::bevy::WidgetryEcsError>()
            .unwrap()
            .diagnostics()
            .next()
            .unwrap();
        assert!(
            matches!(diagnostic.source().unwrap().downcast_ref::<OpenUrlError>().unwrap(), OpenUrlError::MissingResource { root: target, resource: "ShellOpener" } if *target==root)
        );
        app.world_mut()
            .entity_mut(root)
            .remove::<WidgetryOpenUrlState>();
        assert!(
            matches!(WidgetryOpenUrl::set_url_in_world(app.world_mut(),root,"https://bevy.org").unwrap_err().kind(), OpenUrlError::MissingPart { root: target, part: "WidgetryOpenUrlState" } if *target==root)
        );
    }
}
