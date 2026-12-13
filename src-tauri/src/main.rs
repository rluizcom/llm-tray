// Sem janela de console no Windows em release — não remover
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    modelo_app_tauri_lib::run();
}
