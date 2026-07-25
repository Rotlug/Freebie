//! The "Action Button" is the button for download, playing, etc.

use std::{sync::Arc, time::Duration};

use adw::prelude::*;
use relm4::prelude::*;

use crate::{
    game::{self, Game},
    util::downloads,
};

#[derive(Debug)]
pub enum Inbox {
    NewGame(Arc<Game>),
    GameAction(Arc<Game>),
    Update(Arc<Game>),
}

#[derive(Debug)]
pub enum Outbox {
    Clicked,
    Update(Arc<Game>),
}

#[derive(Debug)]
pub enum Command {
    Fail(anyhow::Error, tokio::task::JoinHandle<()>),
    GameInstalled(Arc<Game>),
    GameClosed(Arc<Game>),
}

pub struct ActionButton {
    session: Arc<librqbit::Session>,
    current_game: Option<Arc<Game>>,
}

#[relm4::component(pub async)]
impl AsyncComponent for ActionButton {
    type Input = Inbox;
    type Output = Outbox;
    type Init = ();
    type CommandOutput = Command;

    view! {
        gtk::Button {
            set_label: "Get",
            set_css_classes: &["suggested-action"],

            connect_clicked[sender] => move |_| {
                _ = sender.output(Outbox::Clicked);
            }
        }
    }

    async fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: AsyncComponentSender<Self>,
    ) -> AsyncComponentParts<Self> {
        let session = librqbit::Session::new(downloads()).await.unwrap();
        let model = Self {
            session,
            current_game: None,
        };
        let widgets = view_output!();

        AsyncComponentParts { model, widgets }
    }

    async fn update(
        &mut self,
        message: Self::Input,
        sender: AsyncComponentSender<Self>,
        root: &Self::Root,
    ) {
        match message {
            Inbox::GameAction(game) => {
                let mut state = game.state.write().unwrap();

                match *state {
                    game::State::Uninstalled => {
                        sender.input(Inbox::Update(game.clone()));
                        let game = game.clone();
                        let inbox = sender.input_sender().clone();
                        let session = self.session.clone();

                        sender.oneshot_command(async move {
                            // Background task updating the action button ui
                            let game_tracker = game.clone();
                            let updater_inbox = inbox.clone();
                            let updater = tokio::spawn(async move {
                                loop {
                                    _ = updater_inbox.send(Inbox::Update(game_tracker.clone()));
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                }
                            });

                            let download = match game.download(&session, false).await {
                                Ok(download) => download,
                                Err(err) => return Command::Fail(err, updater),
                            };

                            if let Err(err) = game.install(download).await {
                                return Command::Fail(err, updater);
                            }

                            updater.abort();
                            _ = inbox.send(Inbox::Update(game.clone()));
                            Command::GameInstalled(game)
                        });
                    }
                    game::State::Installed {
                        ref mut is_open, ..
                    } => {
                        *is_open = true;
                        sender.input(Inbox::Update(game.clone()));

                        let game_cmd = game.clone();
                        let inbox = sender.input_sender().clone();
                        sender.oneshot_command(async move {
                            _ = game_cmd.play().await;
                            _ = inbox.send(Inbox::Update(game_cmd.clone()));
                            Command::GameClosed(game_cmd)
                        });
                    }
                    _ => panic!("ActionButton should not be pressable"),
                }
            }
            Inbox::Update(game) => {
                if let Some(current_game) = &self.current_game
                    && current_game.slug != game.slug
                {
                    return;
                }

                let sensitive = Self::sensitive(&game);
                root.set_css_classes(if sensitive {
                    &["suggested-action"]
                } else {
                    &[]
                });
                root.set_sensitive(sensitive);
                root.set_label(&Self::label(&game));
            }
            Inbox::NewGame(game) => self.current_game = Some(game),
        }
    }

    async fn update_cmd(
        &mut self,
        message: Self::CommandOutput,
        sender: AsyncComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match message {
            Command::Fail(err, updater) => {
                dbg!(err);
                updater.abort();
            }
            Command::GameClosed(game) => {
                _ = sender.output(Outbox::Update(game));
            }
            Command::GameInstalled(game) => {
                _ = sender.output(Outbox::Update(game.clone()));
                let state = &*game.state.read().unwrap();
                if let game::State::Installed { exe, .. } = state {
                    println!("Game installed successfuly!");
                    println!("Desktop shortcut found in: {}", exe.display());
                }
            }
        }
    }
}

impl ActionButton {
    fn sensitive(game: &Game) -> bool {
        matches!(
            *game.state.read().unwrap(),
            game::State::Uninstalled | game::State::Installed { is_open: false, .. }
        )
    }

    fn label(game: &Game) -> String {
        let state = &*game.state.read().unwrap();

        match state {
            game::State::Uninstalled => "Get".into(),
            game::State::Preparing => "Preparing for download".into(),
            game::State::Downloading(percentage) => format!("Downloading... ({percentage})"),
            game::State::Installing => "Installing...".into(),
            game::State::Installed { is_open, .. } => {
                if *is_open {
                    "Playing".into()
                } else {
                    "Play".into()
                }
            }
        }
    }
}
