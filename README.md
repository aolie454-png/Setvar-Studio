# Setvar Studio

[English](#english) | [中文](#中文)

![Setvar Studio exterior overview with 3D Setvar pins](docs/images/01-exterior-overview.png)

---

## English

A standalone Windows 3D Setvar configurator for OMSI 2 vehicles, with optional integration for [openOMSI](https://github.com/openOMSI-org/openOMSI) without modifying any openOMSI binaries or original `.cti` repaint files.

Built with Rust, Tauri v2 (WebView2), and Three.js. Frontend assets are bundled into a single executable and work offline without Python or Node.js.

### Changes in 2.1.1

Corrects SD202 body depth, repeated registration decals and ANNAX previews. Improved camera framing for the C2 front and doors and O550 rooftop equipment. Option thumbnails use local geometry and repaint textures.

### Features

- **Real-time 3D preview**: Parses `.bus` / `.ovh`, `Model/*.cfg`, `.o3d` (v1–v7), `.cti`, `.osc` scripts, and `.oft` bitmap fonts directly. Supports articulated buses, script-rendered destination displays, doors open/close animation, lights, and day/night toggle.
- **ETS2-style categorized view**: Splits Setvars into Engine, Transmission, Fuel, and Accessories (Exterior / Interior) with clickable 3D pins, live option thumbnails, auto-focus camera, and automatic hiding of no-op or parent-gated variables.
- **First-person cabin inspection**: Exterior views use orbit controls; Interior (cabin center) and Driver (exact `.bus` camera viewpoint) use left-drag first-person look, mouse-wheel FOV zoom, and `WASD` / Arrow key movement.
- **openOMSI integration**:
  - **Read openOMSI**: Loads the vehicle, livery, and Setvars currently selected in openOMSI (`launcher-duty.json`).
  - **Configure Vehicle**: Writes your configured vehicle, livery, and Setvars back to openOMSI. If openOMSI is closed, it launches openOMSI directly to the Drive screen; if openOMSI is already running, it updates the selected vehicle cleanly.
- **Variable dictionary**: Manage readable names, descriptions, categories, exterior/interior placement, and option labels in a single JSON file (`%USERPROFILE%\.openomsi\setvar-dictionary.json`) or directly from the in-app editor.
- **Non-destructive presets**: Saves presets under `%USERPROFILE%\.openomsi\setvar-presets\`, supports JSON import/export, and optionally writes a brand-new standalone `.cti` repaint without touching existing files.

### Screenshots

| Live Option Thumbnails & Auto-Focus | First-Person Interior View (`WASD` + Look) |
| --- | --- |
| ![Live 3D option thumbnails and variable dictionary description](docs/images/02-option-thumbnails.png) | ![First-person cabin interior view with interior pins](docs/images/03-interior-firstperson.png) |

| Articulated Bus, Headlights & Night Mode |
| --- |
| ![Articulated bus with headlights, night mode, and script matrix](docs/images/04-articulated-night.png) |

### Requirements

- Windows 10/11 (x64) with Microsoft Edge WebView2 Runtime
- An existing OMSI 2 installation (detected automatically from openOMSI's `launcher.json` or common Steam paths)
- Optional: [openOMSI](https://github.com/openOMSI-org/openOMSI)

### Quick Start

1. Download and extract the release archive, then run `setvar-studio.exe` (opens your last used vehicle, openOMSI's current selection, or a random playable bus on first launch).
2. Select a manufacturer, model, and repaint in the top bar—or click **Read openOMSI** to load your current selection from openOMSI.
3. Configure Engine, Transmission, Fuel, or click 3D pins under Accessories.
4. Click **Configure Vehicle** in the top-right corner to apply the vehicle and Setvars to openOMSI.

#### Controls

| Mode | Controls |
| --- | --- |
| Exterior (`车外` / `车尾` / `车顶`) | Left-drag orbit, wheel zoom, right-drag pan |
| Interior & Driver (`车内` / `驾驶位`) | Left-drag look around camera position, `WASD` / Arrow keys move (`Shift` faster, `Q`/`E` down/up), wheel FOV zoom, right-drag shift |
| Detail view | `Esc` return to list |

### Variable Dictionary (`setvar-dictionary.json`)

Created automatically on first run at `%USERPROFILE%\.openomsi\setvar-dictionary.json` (never overwritten if it already exists). Edits reload automatically on save.

You can edit entries inside the app (**Edit Description** on any variable), open the file directly via **Presets → Open Dictionary File**, or click **Export Current Bus Variables** to append untranslated active variables for the loaded vehicle. Community-maintained dictionaries can be downloaded or submitted via [Setvar-Dictionaries](https://github.com/aolie454-png/Setvar-Dictionaries).

Lookup order (later overrides earlier): `global` → `vehicles.<VehicleFolder>` → `vehicles.<Vehicles/Pack/Model.bus>`.

```json
{
  "version": 1,
  "global": {
    "vis_klimaanlage": {
      "label": "Air Conditioning",
      "description": "Switches roof AC unit and cabin ducting",
      "category": "parts",
      "side": "exterior",
      "options": {
        "0": "None",
        "1": "Roof AC"
      }
    }
  },
  "vehicles": {
    "CW_IVECOBUS_LOWENTRY_FAMILY": {
      "sv_front_lights_req": {
        "label": "Front Fog & Headlights",
        "description": "Controls front bumper fog lamps and headlight housing",
        "category": "parts",
        "side": "exterior"
      }
    }
  }
}
```

Accepted values:
- `category`: `engine` / `gearbox` / `fuel` / `parts` (or `引擎` / `变速箱` / `燃料` / `配件`)
- `side`: `exterior` / `interior` (or `外观` / `内饰`)

### CLI & Environment Variables

```powershell
# Companion tray mode (docks a shortcut button while openOMSI launcher is in focus)
.\setvar-studio.exe --companion

# Open directly to a specific bus and repaint
.\setvar-studio.exe --bus "Vehicles/NPG_MAN_NLxx3/A21_2D.bus" --paint "MZK Gorzow #613"
```

| Variable | Purpose |
| --- | --- |
| `OMSI_ROOT` | Override OMSI 2 root directory |
| `OPENOMSI_EXE` | Override path to `openomsi.exe` |
| `OPENOMSI_LAUNCHER_EXE` | Override path to `openomsi-launcher-app.exe` |
| `SETVAR_DICT_PATH` | Override path to `setvar-dictionary.json` |

### Building from Source

Requires Rust (MSVC toolchain), Windows SDK, and WebView2.

```powershell
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --all-targets --no-deps -- -D warnings
```

The compiled executable is placed at `target\release\setvar-studio.exe`. Ignored integration tests (`cargo test --release --locked -- --include-ignored`) validate against locally installed OMSI 2 vehicles.

### License

[MIT](LICENSE). Bundled Three.js files under `ui/vendor/` are also MIT licensed.

---

## 中文

适用于 OMSI 2 车辆与 [openOMSI](https://github.com/openOMSI-org/openOMSI) 的 Windows 原生 3D Setvar 配置器。不修改 openOMSI 任何程序文件，也不破坏原车 `.cti` 涂装文件。

基于 Rust + Tauri v2 (WebView2) + Three.js 构建，静态资源全部内置于单个 `.exe`，离线运行，无需 Python 或 Node.js。

### 2.1.1 更新

修复原版 MAN SD202 车身遮挡、车尾牌照和车号重复问题，补充 ANNAX 线路与目的地预览。改进 C2 前眉、中门及 O550 车顶设备的自动聚焦。缩略图使用本机模型和涂装实时渲染，按需生成并缓存在内存中。

### 主要功能

- **实时 3D 车辆预览**：直接解析 `.bus` / `.ovh`、`Model/*.cfg`、`.o3d`（v1–v7）、`.cti`、`.osc` 脚本及 `.oft` 点阵字库；支持铰接车自动拼接、按原车脚本绘制电显、客门开关动画、车灯与昼夜切换。
- **分类选配与 3D 锚点**：分为「引擎 / 变速箱 / 燃料 / 配件（外观 / 内饰）」四大类；配件页提供车身 3D 可点击圆点、实时选项缩略图与自动聚焦，自动隐藏无实际变化或受前置条件限制的 Setvar。
- **车内 / 驾驶位第一人称视角**：车外支持环绕拖动；车内默认位于车厢正中央，驾驶位读取原车 `.bus` 视角参数，支持左键原地旋转、滚轮缩放视场、`WASD` / 方向键自由移动。
- **与 openOMSI 联动**：
  - **读取 openOMSI**：从顶部左侧一键载入 openOMSI 当前所选车辆、涂装与 Setvar。
  - **配置车辆**：点击右上角「配置车辆」将当前配置写入 openOMSI。若 openOMSI 未启动，则自动启动并切至驾驶界面；若已启动，则自动将 openOMSI 当前车辆更新为配置好的车辆。
- **单文件变量词典**：通过 `%USERPROFILE%\.openomsi\setvar-dictionary.json` 统一管理变量显示名、功能说明、分类、外观/内饰归属及选项名，也支持在软件内直接编辑。
- **无损预设与涂装**：个人预设保存在 `%USERPROFILE%\.openomsi\setvar-presets\`，支持 JSON 导入/导出；也可在预设菜单中安全「另存为独立新涂装 `.cti`」（遇重名自动拦截，绝不覆盖原文件）。

### 界面预览

| 选项实时缩略图、自动聚焦与词典说明 | 车内第一人称视角（左键旋转 + `WASD` 移动） |
| --- | --- |
| ![选项实时缩略图与词典说明](docs/images/02-option-thumbnails.png) | ![车内第一人称视角与内饰圆点](docs/images/03-interior-firstperson.png) |

| 铰接车拼接、车灯与夜间电显 |
| --- |
| ![铰接车夜间与车灯电显预览](docs/images/04-articulated-night.png) |

### 运行环境

- Windows 10/11 (x64)，需系统自带 Microsoft Edge WebView2 Runtime
- 本机已安装 OMSI 2（自动从 openOMSI 的 `launcher.json` 或常见 Steam 路径识别）
- 可选：已安装 [openOMSI](https://github.com/openOMSI-org/openOMSI)

### 快速开始

1. 下载并解压发布包，运行 `setvar-studio.exe`（启动时自动打开你上次查看的车辆或 openOMSI 当前选车，首次使用则随机载入一台可驾驶车辆）。
2. 在顶栏选择厂商、车型与涂装，或直接点左上角 **读取 openOMSI** 载入当前选车。
3. 切换引擎、变速箱、燃料，或在「配件」下点击车身圆点进行改装。
4. 配好后点击右上角 **配置车辆**，即可同步到 openOMSI。

#### 视角操作

| 视角模式 | 操作方式 |
| --- | --- |
| 车外（车外 / 车尾 / 车顶） | 左键拖动旋转，滚轮缩放，右键平移 |
| 车内与驾驶位（车内 / 驾驶位） | 左键按摄像机位置原地旋转，`WASD` / 方向键移动（`Shift` 加速、`Q`/`E` 升降），滚轮缩放视场，右键微调位置 |
| 配件详情页 | `Esc` 返回列表 |

### 变量名称与分类词典（`setvar-dictionary.json`）

首次运行会自动在 `%USERPROFILE%\.openomsi\setvar-dictionary.json` 生成内置常用词典（文件已存在时绝不覆盖）。外部编辑保存后会自动热重载。

操作入口：
- 选中任意变量后点 **编辑说明**，可直接修改名称、说明、分类、外观/内饰并保存。
- 点击 **预设 → 打开词典文件** 可直接用文本编辑器批量编辑；点击 **导出本车变量到词典** 可把当前车辆尚未收录的活动变量一键追加到词典模板中。
- 社区共享词典的下载与投稿见 [Setvar-Dictionaries](https://github.com/aolie454-png/Setvar-Dictionaries)。

匹配优先级（后者覆盖前者）：`global`（全局通用）→ `vehicles.<车辆文件夹名>` → `vehicles.<具体 .bus 路径>`。

```json
{
  "version": 1,
  "global": {
    "vis_klimaanlage": {
      "label": "空调系统",
      "description": "切换车顶空调机组与车内风道样式",
      "category": "配件",
      "side": "外观",
      "options": {
        "0": "无空调",
        "1": "车顶空调"
      }
    }
  },
  "vehicles": {
    "CW_IVECOBUS_LOWENTRY_FAMILY": {
      "sv_front_lights_req": {
        "label": "前雾灯与大灯组",
        "description": "控制前保险杠雾灯及前灯造型",
        "category": "配件",
        "side": "外观"
      }
    }
  }
}
```

字段说明：
- `category`：`引擎` / `变速箱` / `燃料` / `配件`（也支持 `engine` / `gearbox` / `fuel` / `parts`）
- `side`：`外观` / `内饰`（也支持 `exterior` / `interior`）

### 命令行与环境变量

```powershell
# 伴随模式（openOMSI 启动器在前台时在右上角显示快捷入口，托盘常驻）
.\setvar-studio.exe --companion

# 指定初始车辆和涂装
.\setvar-studio.exe --bus "Vehicles/NPG_MAN_NLxx3/A21_2D.bus" --paint "MZK Gorzow #613"
```

| 环境变量 | 说明 |
| --- | --- |
| `OMSI_ROOT` | 手动指定 OMSI 2 安装目录 |
| `OPENOMSI_EXE` | 手动指定 `openomsi.exe` 路径 |
| `OPENOMSI_LAUNCHER_EXE` | 手动指定 `openomsi-launcher-app.exe` 路径 |
| `SETVAR_DICT_PATH` | 手动指定 `setvar-dictionary.json` 路径 |

### 从源码编译

需要 Windows Rust MSVC 工具链、Windows SDK 和 WebView2。

```powershell
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --all-targets --no-deps -- -D warnings
```

编译产物位于 `target\release\setvar-studio.exe`。带 `--include-ignored` 的集成测试依赖本机已安装的 OMSI 2 实车资源。

### 开源协议

本项目采用 [MIT](LICENSE) 协议开源。`ui/vendor/` 目录内置的 Three.js 同样采用 MIT 协议。
