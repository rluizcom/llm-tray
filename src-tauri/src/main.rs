// Sem janela de console no Windows em release — não remover
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    llm_tray_lib::run();
}
