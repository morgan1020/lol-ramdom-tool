fn main() {
    println!("cargo:rerun-if-changed=../src-tauri/icon.ico");
    tauri_winres::WindowsResource::new()
        .set_icon("../src-tauri/icon.ico")
        .set("ProductName", "英雄聯盟抽籤工具")
        .set("FileDescription", "英雄聯盟抽籤工具")
        .compile()
        .expect("無法嵌入 Windows 版本資訊與圖示");
}
