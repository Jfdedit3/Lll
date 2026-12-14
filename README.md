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

## Ollama local
Sélectionnez Ollama (local), démarrez Ollama sur Windows et actualisez le catalogue. Aucun identifiant API nécessaire. Le fournisseur dédié utilise http://127.0.0.1:11434/api/tags et /api/chat, sans proxy ni redirection, en modes Chat et Build. Les modèles cloud accessibles via Ollama peuvent transmettre les données à distance. Pour les API compatibles OpenAI personnalisées, HTTP est permis uniquement sur localhost (normalisé vers 127.0.0.1), 127.0.0.1 et [::1], sans clé ni proxy. Une URL locale Ollama sur le port 11434 sans chemin reçoit /v1 automatiquement. HTTPS et les clés API restent requis pour les API distantes. L'application n'installe pas Ollama et ne télécharge pas de modèles automatiquement.

## Modes Chat et Build
Build possède une conversation dédiée et une zone de saisie permanente, y compris pour un dossier vide. Après autorisation, le modèle reçoit une liste partielle de noms de fichiers (160 maximum) et la conversation récente. Les lectures demandées nécessitent une confirmation explicite ; les contenus autorisés restent en mémoire pendant la session. Le modèle peut proposer plusieurs fichiers, y compris dans de nouveaux sous-dossiers. Chaque fichier est prévisualisé et écrit uniquement après confirmation. Les chemins sensibles et hors projet sont refusés ; ce contrôle applicatif n'est pas un sandbox Windows. Aucun terminal ou script n'est exécuté par l'IA. Le terminal manuel reste disponible. Les réponses doivent respecter un protocole JSON ; si le modèle ne le respecte pas, sa réponse est affichée sans action. OpenCode conserve sa limite de longueur de prompt.

## Interface
Sélecteur de modèles dans une fenêtre indépendante, liste virtualisée, recherche, filtre OpenRouter gratuit et filtre API uniquement. Barre latérale compacte, accueil et cartes centrés, zone de saisie arrondie. Interface Rust native.

## Découverte des modèles
Les fournisseurs externes chargent leur catalogue API, y compris les alias. xAI interroge aussi /v1/language-models. Les fournisseurs connus complètent le résultat avec le catalogue public Models.dev, sans transmettre la clé API à ce site. Les modèles publics absents du résultat authentifié sont marqués « catalogue non vérifié » : leur disponibilité réelle et leur compatibilité Chat Completions dépendent de la clé et du fournisseur. Les alias peuvent désigner un seul modèle sous plusieurs noms. Le nombre d'identifiants API et de références non vérifiées est affiché. Actualiser réinitialise le filtre de recherche. OpenCode reste limité à son catalogue gratuit existant.

## Mises à jour
À partir de v0.4.2, l'application vérifie les Releases publiques de Jfdedit3/Lll au démarrage (désactivable dans Paramètres). Les préversions numériques sont incluses. Une version plus récente est proposée via une bannière et peut être téléchargée directement. L'installateur doit correspondre à la taille et à la somme SHA-256 publiée par GitHub ou dans SHA256.txt ; une seconde vérification est réalisée avant lancement. L'installation nécessite une confirmation et ferme l'application. L'historique Chat et les identifiants Windows restent en place, mais la session Build en mémoire est perdue. L'installateur reste non signé : SHA-256 vérifie l'intégrité, pas une signature Authenticode indépendante. Les versions antérieures à v0.4.2 doivent être mises à jour manuellement une dernière fois.

## Compatibilité xAI
Les modèles xAI dont l'identifiant contient multi-agent utilisent directement /v1/responses avec store=false, sans outils serveur activés et sans fallback automatique. Les autres fournisseurs et modèles conservent leur protocole existant. Les réponses incomplètes sont refusées. Les erreurs HTTP 400 des fournisseurs connus affichent un diagnostic JSON borné avec la clé courante masquée. Build permet de réessayer la dernière demande sans la dupliquer, après confirmation.

## Quota gratuit
Une erreur de quota vient d'OpenCode. L'application la traduit et propose de choisir un autre modèle gratuit puis de réessayer le dernier message, sans le dupliquer. Plusieurs modèles peuvent partager le même quota. Aucun contournement ni basculement automatique vers un modèle payant.

## Build
Sur Windows x64 : cargo test puis cargo build --release. Placer le CLI V2 officiel opencode.exe à côté de l'exécutable pour lancer l'application. GitHub Actions télécharge le CLI officiel et assemble l'installateur avec Inno Setup; le premier build réussi publie une préversion v0.4.3. Les builds suivants restent disponibles dans Actions.

Documentation OpenCode : https://opencode.ai/docs/cli/commands/ et https://opencode.ai/docs/models/.
