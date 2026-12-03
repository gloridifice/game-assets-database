<div align="center">

# Asset Atlas

</div>

<div align="center">

[English](../README.md) | [简体中文](zh-CN.md) | [日本語](ja-JP.md) | Français

</div>

Asset Atlas répertorie vos ressources de jeu locales pour les retrouver, les prévisualiser et les organiser dans un navigateur. Les clients MCP peuvent interroger le même catalogue.

## Démarrage rapide

### Déploiement avec un agent

Donnez cette consigne à un agent capable d’exécuter des commandes sur votre machine :

<details>
<summary>Afficher la consigne de déploiement</summary>

```text
Aide-moi à déployer Asset Atlas sur cette machine :
https://github.com/gloridifice/game-assets-database.git

Avant de commencer, pose-moi les questions suivantes :
1. Dans quel dossier ou sur quel disque stocker la base de données ? (Par défaut : game-assets-database/ dans mon dossier personnel.)
2. Faut-il lancer Asset Atlas au démarrage de la machine ? (Par défaut : non.)
3. Y a-t-il une base Asset Atlas existante à importer ? Si oui, demande-moi dans quel dossier elle se trouve. (Par défaut : aucune.)
4. Faut-il activer MCP ? (Par défaut : oui, en lecture seule.)

Demande-moi de répondre avec le numéro des options à modifier ou de dire « par défaut ». Attends ma réponse avant de lancer le déploiement.
Suis le guide d’installation du dépôt. Sauvegarde toute base existante avant de la migrer.
Si MCP est activé, utilise le même répertoire de données pour MCP et le serveur web. Une fois le déploiement terminé, donne-moi l’URL locale.
```

</details>

### Installation

Sous Windows, [compilez Asset Atlas depuis les sources](#compiler-depuis-les-sources), puis lancez cette commande dans PowerShell depuis la racine du dépôt :

```powershell
.\target\release\game-database.exe serve
```

Sous Linux ou WSL 2, suivez le [guide Linux](../doco/guides/linux-setup.md), puis lancez `./target/release/game-database serve`.

Ouvrez <http://127.0.0.1:4317/>. Choisissez **导入资产 → 本地目录** (Importer des ressources → Dossier local), saisissez le chemin du dossier et cliquez sur **添加并扫描** (Ajouter et analyser).

### Mise à jour

Avant la mise à jour, sauvegardez le catalogue, les fichiers d’origine et les fichiers téléversés. Suivez le [guide de mise à jour sous Windows](../doco/guides/windows-setup.md#upgrade-an-existing-catalog) pour arrêter les anciens processus, recompiler et redémarrer.

## Fonctionnalités

- Indexez les modèles, textures, fichiers audio, shaders et projets de moteur de jeu sans déplacer les fichiers d’origine.
- Recherchez par mot-clé, étiquette, type ou note et enregistrez vos recherches.
- Prévisualisez les modèles 3D et les textures, et écoutez les fichiers audio.
- Consultez les fichiers sources et les dépendances d’une ressource, ainsi que les projets auxquels elle appartient.
- Ajoutez des ressources aux favoris et regroupez-les en collections avec des images de couverture personnalisées.
- Importez depuis un dossier ou un ZIP uniquement les ressources listées dans le [manifeste de collection](../doco/specs/collection-packages.md).
- Renseignez les [licences des ressources](../doco/specs/licenses.md) et joignez les crédits enregistrés aux téléchargements ZIP.
- Interrogez le même catalogue via [MCP](../doco/specs/asset-query-mcp.md) sans démarrer le serveur web. L’importation de fichiers locaux doit être activée explicitement.

## Compiler depuis les sources

Installez la version stable de Rust, Node.js 24 et npm. Exécutez ces commandes dans PowerShell depuis la racine du dépôt :

```powershell
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked
```

Pour l’aide en ligne de commande, lancez `.\target\release\game-database.exe --help`. Pour convertir les modèles avec Blender, consultez la [configuration de la conversion GLB](../doco/guides/windows-setup.md#model-glb-conversion).

## Développement

- [Développement et vérification](../doco/guides/development.md)
- [Architecture et spécifications en vigueur](../doco/architecture.md)
- [Configuration sous Windows, dépannage et enregistrement MCP](../doco/guides/windows-setup.md)
- [Configuration sous Linux et WSL 2](../doco/guides/linux-setup.md)
