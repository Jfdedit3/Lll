# Open Chat Studio

Application Windows 10/11 x64 native en Rust (egui/eframe), sans navigateur ni WebView. Interface sombre inspirée de la maquette.

## Installation
Télécharger OpenChatStudio-Setup-x64.exe dans Releases ou dans les artefacts du workflow Windows installer. Le programme installe l'application et le CLI OpenCode V2 officiel, avec raccourcis et désinstallation. Installateur non signé : Windows peut afficher SmartScreen.

## Fonctionnement
- Catalogue actualisé via la commande officielle opencode models. Seuls les IDs opencode/ ou opencode-go/ explicitement suffixés -free sont proposés. Les modèles gratuits sans ce suffixe ne sont pas inclus par prudence.
- Envoi des conversations via opencode run en mode standalone et un agent conversationnel sans permissions d'outils. Pas de contournement des restrictions de l'API, pas de clé intégrée, pas de fallback vers un modèle payant. Une connexion OpenCode peut être nécessaire : ouvrir Paramètres > Connexion OpenCode, puis actualiser le catalogue.
- Historique local, recherche, nouveau chat, prompts prédéfinis, import de texte et code, copie, arrêt de requête. Les prompts et documents sont envoyés au fournisseur sélectionné. L'historique de l'application est en clair dans %LOCALAPPDATA%/OpenChatStudio/history.json; les sessions archivées du CLI peuvent aussi rester sur le PC.
- Réponses affichées à la fin de la requête (pas encore de streaming). Pas de PDF, images, microphone ni Markdown enrichi dans cette version. Les modèles et quotas gratuits sont déterminés par OpenCode.

## Fournisseurs API
OpenCode reste disponible gratuitement selon ses quotas. Dans Fournisseurs, sélectionnez OpenRouter, OpenAI, xAI, Google Gemini, DeepSeek, Groq, Mistral AI ou une API HTTPS compatible OpenAI personnalisée. Collez votre clé, enregistrez-la dans le Gestionnaire d'identifiants Windows et chargez le catalogue. Sélectionnez explicitement un modèle avant d'envoyer un message. L'ID peut aussi être saisi manuellement pour les API sans catalogue. Aucun fallback automatique entre fournisseurs. Les clés ne sont pas incluses dans le JSON d'historique ni les logs; chaque URL personnalisée possède son propre identifiant Windows. Les appels se font directement en HTTPS sans redirections. Les API externes peuvent être payantes, et les abonnements web ne donnent pas automatiquement accès aux API. Les modèles disponibles ne sont pas tous compatibles avec Chat Completions; cette version gère les conversations texte uniquement. Le contexte complet est envoyé au fournisseur actif, y compris les messages précédents et documents joints. Le bouton Arrêter annule l'attente côté client mais ne garantit pas l'annulation de la facturation distante.

## Modes Chat et Build
Chat est le mode conversationnel sans accès automatique aux fichiers. Build permet de choisir un dossier de projet pour la session, sélectionner un fichier texte existant ou nouveau, confirmer sa lecture et son envoi au fournisseur sélectionné, puis examiner le code complet proposé et autoriser son écriture. Les fichiers hors du dossier, certains chemins sensibles, les fichiers binaires et les fichiers trop volumineux sont refusés. Les modifications concurrentes détectées avant l'écriture sont refusées. Ce contrôle applicatif n'est pas un sandbox Windows et ne protège pas contre tous les changements de chemins concurrents. Le terminal PowerShell est ouvert uniquement sur confirmation et reste manuel, avec vos droits Windows normaux. Pas d'exécution de commandes IA, de scan récursif, ni de modifications multi-fichiers autonomes. Les accès au dossier ne sont pas conservés après fermeture. Les fichiers envoyés sont transmis au fournisseur actif; vérifiez qu'ils ne contiennent pas de secrets. OpenCode conserve ses limites de longueur de prompt.

## Interface
Sélecteur de modèles dans une fenêtre indépendante, liste virtualisée, recherche, filtre OpenRouter gratuit et filtre API uniquement. Barre latérale compacte, accueil et cartes centrés, zone de saisie arrondie. Interface Rust native.

## Découverte des modèles
Les fournisseurs externes chargent leur catalogue API, y compris les alias. xAI interroge aussi /v1/language-models. Les fournisseurs connus complètent le résultat avec le catalogue public Models.dev, sans transmettre la clé API à ce site. Les modèles publics absents du résultat authentifié sont marqués « catalogue non vérifié » : leur disponibilité réelle et leur compatibilité Chat Completions dépendent de la clé et du fournisseur. Les alias peuvent désigner un seul modèle sous plusieurs noms. Le nombre d'identifiants API et de références non vérifiées est affiché. Actualiser réinitialise le filtre de recherche. OpenCode reste limité à son catalogue gratuit existant.

## Quota gratuit
Une erreur de quota vient d'OpenCode. L'application la traduit et propose de choisir un autre modèle gratuit puis de réessayer le dernier message, sans le dupliquer. Plusieurs modèles peuvent partager le même quota. Aucun contournement ni basculement automatique vers un modèle payant.

## Build
Sur Windows x64 : cargo test puis cargo build --release. Placer le CLI V2 officiel opencode.exe à côté de l'exécutable pour lancer l'application. GitHub Actions télécharge le CLI officiel et assemble l'installateur avec Inno Setup; le premier build réussi publie une préversion v0.3.2. Les builds suivants restent disponibles dans Actions.

Documentation OpenCode : https://opencode.ai/docs/cli/commands/ et https://opencode.ai/docs/models/.
