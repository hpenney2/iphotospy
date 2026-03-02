use std::{
    collections::HashSet,
    error::Error,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::{Duration, Instant},
};

use egui::{Color32, RichText};
use egui_async::Bind;
use indicatif::{ProgressBar, ProgressStyle};
use sqlx::{FromRow, SqlitePool, sqlite::SqliteError};
use std::sync::mpsc::{Receiver, Sender, channel};
use tokio::fs;

const SLASH_SPINNER: &str = r"/-\|>";

#[derive(FromRow, Clone, Debug)]
struct Media {
    #[sqlx(try_from = "String")]
    path: PathBuf,
    sidecar: Option<PathBuf>,
    size: u64,
}

#[derive(Debug)]
struct GuiApp {
    active_dir: Option<PathBuf>,
    media: Bind<Vec<Media>, String>,
    progress: usize,
    progress_send: Sender<usize>,
    progress_receive: Receiver<usize>,
}

impl Default for GuiApp {
    fn default() -> Self {
        let (send, receive) = channel();
        GuiApp {
            active_dir: Default::default(),
            media: Default::default(),
            progress: Default::default(),
            progress_send: send,
            progress_receive: receive,
        }
    }
}

impl GuiApp {
    fn new(cc: &eframe::CreationContext) -> Self {
        Self::default()
    }
}

impl eframe::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        ctx.plugin_or_default::<egui_async::EguiAsyncPlugin>();

        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui
                        .add_enabled(
                            !self.media.is_pending(),
                            egui::Button::new("Open device folder"),
                        )
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_folder()
                        && (self.active_dir.is_none() || &path != self.active_dir.as_ref().unwrap())
                    {
                        self.active_dir = Some(path);
                        self.media.clear();
                    }

                    if ui.button("Quit").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                })
            })
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(path) = &self.active_dir {
                if let Some(media) = self.media.read_or_request({
                    let path = path.to_str().unwrap().to_owned();
                    let send = self.progress_send.clone();
                    || async move {
                        read_dcim(&[&path, "DCIM"].iter().collect::<PathBuf>(), Some(send))
                            .await
                            .map_err(|e| e.to_string())
                    }
                }) {
                    match media {
                        Ok(media) => {
                            ui.label(format!("Found {} items :3", media.len()));
                        }
                        Err(err) => {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    RichText::new(format!("Error: {}", err)).color(Color32::RED),
                                )
                            });
                        }
                    };
                } else {
                    self.progress = self
                        .progress_receive
                        .try_iter()
                        .last()
                        .unwrap_or(self.progress);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "Found {} media files... ({}s)",
                            self.progress,
                            self.media.since_started().floor()
                        ));
                    });
                }
            } else {
                ui.centered_and_justified(|ui| ui.label("Select a folder from the File menu."));
            }
        });
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // let db_url = format!("sqlite://{}/PhotoData/Photos.sqlite", DEV_LOCATION);
    // let dcim: PathBuf = [DEV_LOCATION, "DCIM"].iter().collect();

    // let db = SqlitePool::connect(&db_url)
    //     .await
    //     .unwrap_or_else(|err| panic!("[!] Error connecting to {}: {:?}", db_url, err));

    // let photos = read_dcim(&dcim).await?;
    // let favorites = get_favorites(&db, DEV_LOCATION).await?;
    // let filtered: Vec<&Media> = photos
    //     .iter()
    //     .filter(|x| !favorites.contains(&x.path))
    //     .collect();
    // println!(
    //     "discovered {} items; {} favorited; {} left after filtering. {} items had sidecar (.AAE) files",
    //     photos.len(),
    //     favorites.len(),
    //     filtered.len(),
    //     photos.iter().filter(|x| x.sidecar.is_some()).count()
    // );

    eframe::run_native(
        "iPhotoSpy",
        eframe::NativeOptions::default(),
        Box::new(|cc| Ok(Box::new(GuiApp::new(cc)))),
    )?;

    Ok(())
}

async fn read_dcim(
    dcim: &Path,
    progress: Option<Sender<usize>>,
) -> Result<Vec<Media>, Box<dyn Error>> {
    if !dcim.is_dir() {
        return Err("bad DCIM (directory does not exist)".into());
    }

    let mut photos: Vec<Media> = Vec::new();

    let pb = ProgressBar::new_spinner().with_style(
        ProgressStyle::with_template("[{elapsed}] {spinner} {msg}")
            .unwrap()
            .tick_chars(SLASH_SPINNER),
    );
    pb.enable_steady_tick(Duration::from_millis(200));

    // iterate over the dir stream; for loops aren't supported for async read_dir yet
    let mut dir = fs::read_dir(dcim).await?;
    while let Some(entry) = dir.next_entry().await? {
        let path = entry.path();
        if path.is_dir() {
            let mut inner = fs::read_dir(path).await?;
            while let Some(file) = inner.next_entry().await? {
                let file_path = file.path();
                if file_path.is_file() && file_path.extension().is_some_and(|x| x != "AAE") {
                    let mut possible_sidecar = file_path.clone();
                    possible_sidecar.set_extension("AAE");
                    let sidecar = if let Ok(true) = fs::try_exists(&possible_sidecar).await {
                        Some(possible_sidecar)
                    } else {
                        None
                    };

                    pb.set_message(format!(
                        "[{} files] {}{}",
                        photos.len() + 1,
                        file.path().to_str().unwrap(),
                        if let Some(sidecar) = &sidecar {
                            format!(" (with sidecar {}", sidecar.to_str().unwrap())
                        } else {
                            String::new()
                        }
                    ));

                    photos.push(Media {
                        path: file_path,
                        size: file.metadata().await?.size(),
                        sidecar,
                    });

                    if let Some(send) = &progress {
                        send.send(photos.len())?;
                    }
                }
            }
        }
    }

    pb.finish();

    Ok(photos)
}

async fn get_favorites(db: &SqlitePool, root: &str) -> Result<HashSet<PathBuf>, sqlx::Error> {
    let favs: HashSet<PathBuf> = sqlx::query_as::<_, (String,)>(
        r#"SELECT
                CONCAT(?, "/", ZDIRECTORY, "/", ZFILENAME) as "path"
                FROM ZASSET
                WHERE ZFAVORITE = TRUE
                ORDER BY ZADDEDDATE;"#,
    )
    .bind(root)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|x| {
        let mut path = PathBuf::from(root);
        path.push(x.0);
        path
    })
    .collect();

    Ok(favs)
}
