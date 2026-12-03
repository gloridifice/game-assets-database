<div align="center">

# Asset Atlas

</div>

<div align="center">

[English](../README.md) | [简体中文](zh-CN.md) | 日本語 | [Français](fr-FR.md)

</div>

Asset Atlas はローカルのゲームアセットを管理するカタログです。ブラウザーでアセットを探したり、プレビューしたり、整理したりできます。MCP からも同じカタログを検索できます。

## クイックスタート

### エージェントにセットアップを任せる

ローカルでコマンドを実行できるエージェントに、次のプロンプトを渡してください。

<details>
<summary>セットアップ用プロンプトを表示</summary>

```text
このマシンに Asset Atlas をセットアップしてください。
https://github.com/gloridifice/game-assets-database.git

作業を始める前に、次の点を確認してください。
1. データベースをどのフォルダーまたはドライブに保存しますか？（既定：ホームディレクトリ内の game-assets-database/）
2. マシンの起動時に Asset Atlas を自動で起動しますか？（既定：しない）
3. 取り込む既存の Asset Atlas データベースはありますか？ ある場合は、そのフォルダーを聞いてください。（既定：なし）
4. MCP を有効にしますか？（既定：有効、読み取り専用）

変更したい項目には番号を添えて答えるか、「既定のまま」と答えるよう案内し、返事を待ってから作業を始めてください。
リポジトリのセットアップガイドに従ってください。既存のデータベースを移行する場合は、事前にバックアップしてください。
MCP を有効にする場合は、Web サーバーと同じデータディレクトリを使用してください。作業が終わったら、ローカルの URL を教えてください。
```

</details>

### インストール

Windows で Asset Atlas を[ソースからビルド](#ソースからビルド)した後、リポジトリのルートで PowerShell を開き、次のコマンドを実行します。

```powershell
.\target\release\game-database.exe serve
```

Linux または WSL 2 では、[Linux セットアップガイド](../doco/guides/linux-setup.md)に従ってビルドし、`./target/release/game-database serve` を実行します。

<http://127.0.0.1:4317/> を開きます。**导入资产 → 本地目录**（アセットをインポート → ローカルフォルダー）を選び、アセットが入ったフォルダーのパスを入力して **添加并扫描**（追加してスキャン）をクリックします。

### 更新

更新前に、カタログ、元ファイル、アップロードしたファイルをバックアップします。[Windows の更新ガイド](../doco/guides/windows-setup.md#upgrade-an-existing-catalog)に従って、旧バージョンのプロセスを停止し、再ビルドして起動します。

## 主な機能

- モデル、テクスチャ、音声、シェーダー、ゲームエンジンのプロジェクトを、元ファイルを移動せずにインデックスに登録。
- キーワード、タグ、アセットの種類、評価で検索。検索条件は保存可能。
- 3D モデルとテクスチャのプレビュー、音声の再生。
- アセットの元ファイル、依存関係、所属プロジェクトを確認。
- アセットをお気に入りに登録し、カバー画像を設定できるコレクションに整理。
- フォルダーや ZIP から、[コレクションのマニフェスト](../doco/specs/collection-packages.md)に記載されたアセットだけをインポート。
- [アセットのライセンス](../doco/specs/licenses.md)を記録し、保存済みのクレジット表記をダウンロード用 ZIP に同梱。
- Web サーバーを起動せずに [MCP](../doco/specs/asset-query-mcp.md) から同じカタログを検索。ローカルファイルのインポートは明示的に有効にする必要があります。

## ソースからビルド

Rust の安定版、Node.js 24、npm をインストールします。リポジトリのルートで PowerShell から次を実行します。

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
```

コマンドラインのヘルプは `.\target\release\game-database.exe --help` で表示できます。Blender でモデルを変換する場合は、[GLB 変換の設定](../doco/guides/windows-setup.md#model-glb-conversion)を参照してください。

## 開発

- [開発と検証](../doco/guides/development.md)
- [アーキテクチャと現行仕様](../doco/architecture.md)
- [Windows のセットアップ、トラブルシューティング、MCP の登録](../doco/guides/windows-setup.md)
- [Linux と WSL 2 のセットアップ](../doco/guides/linux-setup.md)
