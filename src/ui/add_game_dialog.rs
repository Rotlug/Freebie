use adw::prelude::*;
use relm4::prelude::*;
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
    time::Duration,
};

use crate::{
    app::ActiveGames,
    game::{self, Game},
    igdb::MetadataManager,
    util::slug::SlugExt,
};

pub struct AddGameDialog {
    game_name: String,
    launcher_type: LauncherType,
    root_window: adw::Window,
    active_games: ActiveGames,
    metadata: Arc<MetadataManager>,
}

#[derive(Debug)]
pub enum Inbox {
    Present,
    NameChanged(String),
    LauncherTypeChanged(LauncherType),
    PickExe,
    ExeSelected(PathBuf),
    Cancel,
    Add,
}

#[derive(Debug)]
pub enum Outbox {
    GameAdded,
    Cancelled,
}

#[derive(Debug)]
pub enum LauncherType {
    Windows(Option<PathBuf>),
    Native(String),
}

#[relm4::component(pub async)]
impl AsyncComponent for AddGameDialog {
    type Input = Inbox;
    type Output = Outbox;
    type Init = (adw::Window, ActiveGames, Arc<MetadataManager>);
    type CommandOutput = ();

    view! {
        adw::Dialog {
            set_title: "Add Game",
            set_content_width: 500,

            // Automatically close the dialog when the user clicks out or hits Escape
            set_can_close: true,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    set_show_start_title_buttons: false,
                    set_show_end_title_buttons: false,

                    #[name = "cancel_button"]
                    pack_start = &gtk::Button {
                        set_label: "Cancel",
                        connect_clicked => Inbox::Cancel,
                    },

                    #[name = "add_button"]
                    pack_end = &gtk::Button {
                        set_label: "Add",
                        add_css_class: "suggested-action",

                        #[watch]
                        set_sensitive: model.is_sensitive(),

                        connect_clicked => Inbox::Add,
                    },
                },

                #[wrap(Some)]
                set_content = &adw::PreferencesPage {
                    add = &adw::PreferencesGroup {
                        #[name = "game_name_row"]
                        add = &adw::EntryRow {
                            set_title: "Game Name",
                            connect_changed[sender] => move |row| {
                                sender.input(Inbox::NameChanged(row.text().to_string()));
                            }
                        },

                        add = &adw::ActionRow {
                            set_title: "Installation Type",

                            #[name = "launcher_type_row"]
                            add_suffix = &adw::ToggleGroup {
                                set_valign: gtk::Align::Center,

                                connect_active_name_notify[sender] => move |toggle_group| {
                                    sender.input(Inbox::LauncherTypeChanged(match toggle_group.active_name().as_deref() {
                                        Some("native") => LauncherType::Native(String::new()),
                                        _ => LauncherType::Windows(None),
                                    }));
                                },

                                add = adw::Toggle::builder().label("Windows").name("windows").build(),
                                add = adw::Toggle::builder().label("Native").name("native").build(),
                            }
                        },

                        #[name = "select_exe_row"]
                        add = &adw::ActionRow {
                            #[watch]
                            set_visible: matches!(model.launcher_type, LauncherType::Windows {..}),

                            #[watch]
                            set_title: "Executable",

                            #[watch]
                            set_subtitle: &model.exe_subtitle(),

                            add_suffix = &gtk::Button {
                                set_valign: gtk::Align::Center,
                                set_icon_name: "document-open-symbolic",
                                set_tooltip_text: Some("Select File"),
                                add_css_class: "flat",

                                connect_clicked => Inbox::PickExe,
                            }
                        },

                        #[name = "native_command_row"]
                        add = &adw::EntryRow {
                            #[watch]
                            set_visible: matches!(model.launcher_type, LauncherType::Native(..)),

                            set_title: "Command",
                            connect_changed[sender] => move |row| {
                                sender.input(Inbox::LauncherTypeChanged(LauncherType::Native(row.text().into())));
                            }
                        }
                    }
                }
            }
        }
    }

    async fn init(
        init: Self::Init,
        root: Self::Root,
        sender: AsyncComponentSender<Self>,
    ) -> AsyncComponentParts<Self> {
        let (root_window, active_games, metadata) = init;

        let model = Self {
            game_name: String::new(),
            launcher_type: LauncherType::Windows(None),
            root_window,
            active_games,
            metadata,
        };
        let widgets = view_output!();

        AsyncComponentParts { model, widgets }
    }

    async fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        message: Self::Input,
        sender: AsyncComponentSender<Self>,
        root: &Self::Root,
    ) {
        match message {
            Inbox::Present => {
                self.reset();

                widgets.game_name_row.set_text("");
                widgets.launcher_type_row.set_active_name(Some("windows"));
                widgets.select_exe_row.set_subtitle(&self.exe_subtitle());
                widgets.native_command_row.set_text("");

                root.present(Some(&self.root_window));
            }
            Inbox::NameChanged(name) => {
                self.game_name = name;
            }
            Inbox::PickExe => {
                let inbox = sender.input_sender().clone();

                open_executable_picker(&self.root_window, move |path| {
                    _ = inbox.send(Inbox::ExeSelected(path));
                });
            }
            Inbox::ExeSelected(path) => {
                if let LauncherType::Windows(ref mut exe) = self.launcher_type {
                    *exe = Some(path);
                }
            }
            Inbox::Cancel => {
                root.close();
                _ = sender.output(Outbox::Cancelled);
            }
            Inbox::Add => {
                let slug = self.game_name.slug();
                root.close();

                let Ok(mut metas) = self.metadata.get_games(&[&slug]).await else {
                    return;
                };
                let Some(meta) = metas.remove(&slug) else {
                    return;
                };

                let game = Arc::new(Game {
                    link: String::new(),
                    size: None,
                    slug: self.game_name.slug(),
                    metadata: meta,
                    state: Arc::new(RwLock::new(game::State::Installed {
                        launcher: match &self.launcher_type {
                            LauncherType::Windows(Some(exe)) => game::Launcher::Windows {
                                exe: exe.to_owned(),
                                path: exe.parent().unwrap().into(),
                            },
                            LauncherType::Native(command) => {
                                game::Launcher::Native(command.clone())
                            }
                            _ => unreachable!(),
                        },
                        time_played: Duration::default(),
                        is_open: false,
                    })),
                });

                self.active_games
                    .lock()
                    .unwrap()
                    .insert(game.slug.clone(), game.clone());
                _ = sender.output(Outbox::GameAdded);
            }
            Inbox::LauncherTypeChanged(launcher_type) => {
                if let LauncherType::Windows(..) = launcher_type {
                    widgets.native_command_row.set_text("");
                }

                self.launcher_type = launcher_type;
            }
        }

        self.update_view(widgets, sender);
    }
}

impl AddGameDialog {
    fn exe_subtitle(&self) -> String {
        match &self.launcher_type {
            LauncherType::Windows(Some(path)) => path.display().to_string(),
            _ => String::from("Select the .exe file of the game"),
        }
    }

    fn is_sensitive(&self) -> bool {
        match &self.launcher_type {
            LauncherType::Windows(Some(_)) => true,
            LauncherType::Native(command) => !command.is_empty(),
            _ => false,
        }
    }

    fn reset(&mut self) {
        self.launcher_type = LauncherType::Windows(None);
        self.game_name = String::new();
    }
}

/// Opens a file dialog restricted to executables (.exe, .lnk)
pub fn open_executable_picker<W, F>(parent_window: &W, on_success: F)
where
    W: IsA<gtk::Window>,
    F: FnOnce(PathBuf) + 'static,
{
    let file_picker = gtk::FileDialog::new();
    file_picker.set_title("Pick Executable");

    // Configure the file filters
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Executables (*.exe, *.lnk)"));
    filter.add_suffix("exe");
    filter.add_suffix("lnk");

    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    file_picker.set_filters(Some(&filters));

    // Open the dialog
    file_picker.open(
        Some(parent_window),
        gtk::gio::Cancellable::NONE,
        move |file| {
            if let Ok(file) = file
                && let Some(path) = file.path()
            {
                on_success(path);
            }
        },
    );
}
