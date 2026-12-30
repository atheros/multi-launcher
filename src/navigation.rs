use super::{Filter, HashMap, HashSet, PathBuf, TreeItem, projects};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Root,
    Folder,
    Repository,
    Multi,
    Package,
}

pub struct Node {
    pub kind: Kind,
    pub label: String,
    pub repo: Option<PathBuf>,
    children: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Navigation {
    pub roots: Vec<PathBuf>,
    pub nodes: HashMap<PathBuf, Node>,
}

impl Navigation {
    pub fn from_scan(scan: &projects::Scan) -> Self {
        let mut nodes = HashMap::new();
        let multi: HashSet<_> = scan
            .projects
            .iter()
            .filter(|p| p.repo != p.path)
            .map(|p| &p.repo)
            .collect();
        for p in &scan.projects {
            let kind = if p.repo != p.path {
                Kind::Package
            } else if multi.contains(&p.repo) {
                Kind::Multi
            } else {
                Kind::Repository
            };
            nodes.insert(
                p.path.clone(),
                Node {
                    kind,
                    label: p.name.clone(),
                    repo: Some(p.repo.clone()),
                    children: vec![],
                },
            );
        }
        // Keep the first level of each scan folder. Deeper down, only keep
        // directories on the way to a Git repository or a package.
        for path in scan
            .roots
            .iter()
            .chain(&scan.folders)
            .chain(scan.projects.iter().map(|p| &p.path))
        {
            for dir in path.ancestors() {
                let root = scan.roots.iter().any(|r| r == dir);
                nodes.entry(dir.to_owned()).or_insert_with(|| Node {
                    kind: if root { Kind::Root } else { Kind::Folder },
                    label: projects::name(dir),
                    repo: None,
                    children: vec![],
                });
                if root {
                    break;
                }
            }
        }
        let mut paths = nodes.keys().cloned().collect::<Vec<_>>();
        paths.sort_by_cached_key(|path| (nodes[path].label.to_lowercase(), path.clone()));
        for path in paths {
            if let Some(parent) = path.parent().and_then(|p| nodes.get_mut(p)) {
                parent.children.push(path);
            }
        }
        Self {
            roots: scan.roots.clone(),
            nodes,
        }
    }

    pub fn items(
        &self,
        query: &str,
        filter: Filter,
        flat: bool,
        expanded: &HashSet<PathBuf>,
        matches: &impl Fn(&PathBuf) -> bool,
    ) -> Vec<TreeItem> {
        let visible = |path: &PathBuf| {
            matches(path)
                && (query.is_empty()
                    || self.nodes[path].label.to_lowercase().contains(query)
                    || path.to_string_lossy().to_lowercase().contains(query))
        };
        if flat {
            let mut projects = self
                .nodes
                .iter()
                .filter(|(path, node)| node.repo.is_some() && visible(path))
                .collect::<Vec<_>>();
            projects.sort_by_cached_key(|(path, node)| (node.label.to_lowercase(), *path));
            return projects
                .into_iter()
                .map(|(path, node)| {
                    TreeItem::new(path.to_string_lossy().into_owned(), node.label.clone())
                })
                .collect();
        }
        let filtered = filter != Filter::All || !query.is_empty();

        // Insert visible paths with their parents, preserving the original
        // folder structure even if a repository itself is filtered out.
        fn build(
            nav: &Navigation,
            path: &PathBuf,
            filtered: bool,
            expanded: &HashSet<PathBuf>,
            visible: &impl Fn(&PathBuf) -> bool,
        ) -> Option<TreeItem> {
            let node = &nav.nodes[path];
            let children = node
                .children
                .iter()
                .filter_map(|child| build(nav, child, filtered, expanded, visible))
                .collect::<Vec<_>>();
            if children.is_empty() && !visible(path) {
                return None;
            }
            Some(
                TreeItem::new(path.to_string_lossy().into_owned(), node.label.clone())
                    .expanded(filtered || expanded.contains(path))
                    .children(children),
            )
        }
        self.roots
            .iter()
            .filter_map(|p| build(self, p, filtered, expanded, &visible))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folders_and_repositories_share_one_alphabetical_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in ["alpha/.git", "Beta", "gamma/.git", "Zoo"] {
            std::fs::create_dir_all(root.join(rel)).unwrap();
        }
        let nav = Navigation::from_scan(&projects::discover(vec![root.to_owned()]));
        assert_eq!(
            nav.nodes[root].children,
            ["alpha", "Beta", "gamma", "Zoo"].map(|name| root.join(name))
        );
    }

    #[test]
    fn folders_and_filtered_ancestors() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in [
            "games/repo/.git",
            "games/repo/apps/web",
            "empty",
            "tools/.git",
        ] {
            std::fs::create_dir_all(root.join(rel)).unwrap();
        }
        let package = root.join("games/repo/apps/web");
        std::fs::write(package.join("package.json"), "{}").unwrap();
        let scan = projects::discover(vec![root.to_owned()]);
        let nav = Navigation::from_scan(&scan);
        assert_eq!(nav.nodes[root].kind, Kind::Root);
        assert_eq!(nav.nodes[&root.join("empty")].kind, Kind::Folder);
        assert_eq!(nav.nodes[&root.join("games/repo")].kind, Kind::Multi);
        assert_eq!(nav.nodes[&root.join("tools")].kind, Kind::Repository);
        assert_eq!(nav.nodes[&package].label, "repo:web");
        for filter in [Filter::Running, Filter::Active] {
            let items = nav.items("", filter, false, &HashSet::new(), &|p| p == &package);
            assert_eq!(items.len(), 1);
            let mut item = &items[0];
            for label in ["games", "repo", "apps", "repo:web"] {
                assert!(item.is_expanded());
                assert_eq!(item.children.len(), 1);
                item = &item.children[0];
                assert_eq!(item.label.as_ref() as &str, label);
            }
            let flat = |query: &str| {
                nav.items(query, filter, true, &HashSet::new(), &|p| {
                    p == &package || p == &root.join("tools")
                })
            };
            let items = flat("");
            assert_eq!(items.len(), 2);
            assert!(items.iter().all(|item| item.children.is_empty()));
            assert_eq!(items[0].label.as_ref() as &str, "repo:web");
            assert_eq!(items[1].label.as_ref() as &str, "tools");
            assert_eq!(flat("games")[0].id, items[0].id);
            assert_eq!(flat("repo:web").len(), 1);
            assert!(flat("empty").is_empty());
        }
    }
}
