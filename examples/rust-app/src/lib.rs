use std::rc::Rc;

use nsh_base::theme;
use nsh_core::element::desktop::window;
use nsh_core::prelude::*;
use nsh_permissions::{Permission, Permissions, status_wire_name};

#[native_module("rust-app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    window().id("main").content(|| screen(Permissions::new()))
}

pub fn screen(permissions: Permissions) -> impl IntoElement {
    let owner = Owner::current();
    let status = signal("camera checking".to_owned());
    let inflight = stored(None::<Spawned<()>>);
    let refresh: Rc<dyn Fn()> = Rc::new(move || {
        let permissions = permissions.clone();
        let task = owner.run(|| {
            spawn(async move {
                let text = match permissions.check(Permission::Camera).await {
                    Ok(value) => format!("camera {}", status_wire_name(value)),
                    Err(error) => format!("camera error {}", error.code()),
                };
                status.set(text);
            })
        });
        drop(inflight.replace(Some(task)));
    });
    refresh();
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_6()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(text("nsh-permissions"))
        .child(text(move || status.get()))
        .child(
            view()
                .test_id("refresh")
                .role(AccessibilityRole::Button)
                .label("Refresh")
                .on_press(move || refresh())
                .child(text("Refresh")),
        )
}
