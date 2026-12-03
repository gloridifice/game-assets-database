<div align="center">

# Asset Atlas

</div>

<div align="center">

[English](../README.md) | 简体中文 | [日本語](ja-JP.md) | [Français](fr-FR.md)

</div>

Asset Atlas 是一个本地游戏资产库。你可以在浏览器里查找、预览和整理资产，也可以通过 MCP 查询同一个资产库。

## 快速开始

### 让 Agent 帮你部署

把下面这段提示词交给能在本机运行命令的 Agent：

<details>
<summary>展开部署提示词</summary>

```text
帮我在本机部署 Asset Atlas：
https://github.com/gloridifice/game-assets-database.git

开始前请先问我：
1. 数据库放在哪个目录或盘？（默认：用户主目录下的 game-assets-database/）
2. 是否开启开机自启？（默认：关）
3. 是否要导入已有的 Asset Atlas 数据库？如果有，请问我数据库所在的目录。（默认：无）
4. 是否开启 MCP？（默认：开，只读）

请让我按编号回复要调整的选项，或回复「按默认」。收到回复后再部署。
按仓库的安装指南操作。如果要迁移已有数据库，先备份。
如果开启 MCP，让它与 Web 服务使用同一个数据目录。部署完成后告诉我本地访问地址。
```

</details>

### 安装

在 Windows 上[从源码构建](#从源码构建) Asset Atlas 后，在仓库根目录打开 PowerShell 并运行：

```powershell
.\target\release\game-database.exe serve
```

在 Linux 或 WSL 2 上，按 [Linux 设置指南](../doco/guides/linux-setup.md) 构建并运行 `./target/release/game-database serve`。

打开 <http://127.0.0.1:4317/>。选择 **导入资产 → 本地目录**，填入资产所在的目录路径，再点击 **添加并扫描**。

### 更新

更新前先备份资产库、原始文件和上传的文件。按照 [Windows 升级指南](../doco/guides/windows-setup.md#upgrade-an-existing-catalog) 停止旧进程、重新构建并启动。

## 功能

- 就地索引模型、纹理、音频、着色器和游戏引擎项目，不移动原始文件。
- 按关键词、标签、资产类型或评分搜索，也可以保存检索条件。
- 预览 3D 模型和纹理，播放音频。
- 查看资产的源文件、依赖关系和所属项目。
- 收藏常用资产，将资产整理到可自定义封面的合集中。
- 从目录或 ZIP 导入合集时，只索引[清单](../doco/specs/collection-packages.md)中列出的资产。
- 记录[资产许可证](../doco/specs/licenses.md)，并在 ZIP 下载中附上已保存的署名信息。
- 无需启动 Web 服务，即可通过 [MCP](../doco/specs/asset-query-mcp.md) 查询同一个资产库。本地导入功能需要显式启用。

## 从源码构建

安装 Rust 稳定版、Node.js 24 和 npm。在仓库根目录的 PowerShell 中运行：

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
```

运行 `.\target\release\game-database.exe --help` 查看命令行帮助。需要用 Blender 转换模型时，请参阅 [GLB 转换配置](../doco/guides/windows-setup.md#model-glb-conversion)。

## 开发

- [开发与验证](../doco/guides/development.md)
- [架构与现行规格](../doco/architecture.md)
- [Windows 设置、故障排查和 MCP 注册](../doco/guides/windows-setup.md)
- [Linux 和 WSL 2 设置](../doco/guides/linux-setup.md)
