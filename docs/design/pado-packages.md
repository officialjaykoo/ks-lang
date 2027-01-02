# Packages and projects

How `pado.toml`, `pado add` and builds of a project folder work. All of [the jobs](#jobs) are built. Decided before (`docs/DECISIONS.md`): packages are GitHub repositories with version tags, `pado add` fetches them, there is no registry, and one impl for each (trait, type) with the orphan rule by package. The new rules of the language are under [Decided by J](#decided-by-j).

All of it is in `compiler/` only. `compiler/` and std are not packages. `pado build file.pa` outside of a project stays as it is.

## A project

```
app/
  pado.toml
  pado.lock        written by `pado add`, committed
  src/main.pa    the program, if there is one
  src/lib.pa     what other packages see as `app`, if it is a library
  build/         results, not committed
```

```toml
[package]
name = "app"
pado = "0.1.0"          # optional: the oldest pado that can build it

[dependencies]
json = "github.com/officialjaykoo/pado-packages/json@1.2.0"
shapes = "../shapes"   # a folder, only while developing

[link]
dirs = ["lib"]         # optional: like `-L`, seen from this folder
```

- **No version of its own.** The git tag `v1.2.0` (or `FOLDER/v1.2.0` for a package in a subfolder, as in Go) is the version. A second one in the file could only be wrong.
- **The name of a dependency** is the word on the left. It is a Pado name (snake_case, no keyword, not `std`).
- **A folder as a dependency** is allowed only in the project that is built. A fetched package that has one is an error, as the folder is not there.
- **The file is TOML**, but `pado` reads only this much of it: tables with one name, strings, lists of strings, comments. All else, also an unknown key, is an error with its line (`driver/toml.pa`, `driver/manifest.pa`). A key that is passed over in silence would be a wrong build.

| Command | What it does |
|---|---|
| `pado new NAME` (`--lib`) | Makes the folder with `pado.toml`, `src/main.pa` or `src/lib.pa`, and `.gitignore` |
| `pado add REPO[@VERSION]` | Adds or changes a dependency, without a version the newest tag that is no pre-release; writes `pado.toml` and `pado.lock` |
| `pado add` | Makes `pado.lock` fit a `pado.toml` that was edited by hand, also after a line was removed |
| `pado build`, `run` | `src/main.pa` to `build/NAME`. All options stay |
| `pado test` | The tests of all files in `src`, also of those that nothing uses. Not those of dependencies |
| `pado check`, `fix` | All files in `src`. `fix` never writes into a dependency |

A file in `src` with a name that no `use` can have, and two files for one module (`a.pa` and `a/mod.pa`), are errors, so that no file is passed over.

Without a file, a command takes the nearest `pado.toml` in this folder or above it. With a file it works as now, and the nearest `pado.toml` above that file only adds its dependencies. That is enough for `examples/`.

There is no `remove`, `update`, `publish` or workspace: an edit and `pado add`, `pado add REPO`, `git tag` and a folder as a dependency do the same.

## Versions

**Minimal version selection, as in Go.** `1.2.0` means "at least 1.2.0, below 2". From all that the packages of a program ask for, the highest of these minimums is taken, never a newer one.
- It needs no solver, only a walk over the `pado.toml` files.
- A new tag somewhere changes no program. Only `pado add` does.
- Cargo takes the newest that fits. That needs a solver, and a lock file to be repeatable at all.

**One version of a package in a program.** If one part asks for 1.x and another for 2.x, that is an error that names both ways to it. Two versions would be two different types `json.Value`, two libraries in C with the same symbols, and more code. All of 0.x counts as one line, as in Go: Cargo's rule (0.6 and 0.7 do not fit) would stop too many programs while everything is young. If a 0.x broke something, the type checker says where.

`pado add` and a build do the same walk (`Store.need_all` in `driver/fetch.pa`), so a build sees any edit of a `pado.toml` that the lock file does not have.

A package is known by its repository in lower case plus any subfolder path (`github.com/owner/repo/FOLDER`), as GitHub does not tell `A/B` from `a/b` while git paths are case-sensitive. Two packages in one repository can have different versions in the same program. Packages that depend on each other in a circle are an error.

## The lock file

One line for each version that some package of the program asks for, sorted, no TOML. So a version can have a line and not be used, as a higher one is: what it needs counts too, as in Go, and a build has to find the same. It is made to be compared and merged:

```
github.com/officialjaykoo/pado-json 1.2.0 631bc8eb8f9a1b899e6e95c88b2284be15656cde 9f86d081884c7d65...
```

- **The commit** says what to fetch, so a moved tag changes nothing for those who have the line. If `pado add` sees that the tag of a locked version is at another commit, it is an error. Whoever wants the new one deletes the line.
- **The hash** is SHA-256 over a list with one line, `HASH  PATH`, for `pado.toml` and each `.pa` file under `src`, sorted by path. That is the way of Go's `go.sum`. Zig also hashes only the files that belong to the package. The commit alone is SHA-1, and git checks it only when it fetches.
- **Builds never change the file.** `build` and the others check that it fits all `pado.toml` files, fetch what is missing by its commit, and else say `run pado add`. So a build on another machine is the same or fails.
- **The first `pado add` trusts what GitHub gives.** Only from then on is a change found. Go has a public log for that first time, which is a server to run.

Each build makes the hash of each package again from its files and compares it with `pado.lock`, so a changed file in the cache, one that is missing and one too many are found at once. This took 8 ms for a package of 1.6 MB (cloud machine, median of 7). `COMMIT.hash` next to the folder has the hash from the time of the fetch: without it, `pado add` would write that of a changed file into a new lock file.

## Fetching

**With the installed `git`.** Std has no TLS, and archives over HTTPS would need that, `zip` or `tar`, and a way to log in. Git has all of it, and private repositories work. Without git, only `pado add` and a first build fail, with an error that says so. Git may not ask for a name or a password, as nobody may be there to answer: a private repository works if git has them stored. A server that does not answer is an error after two minutes.

- **Versions:** `git ls-remote --tags URL`.
- **Code:** one shared bare repository (`github.com/OWNER/REPO/git`) per GitHub repository, `git fetch --depth 1` of all missing commits for that repository in one call, then a checkout with `--work-tree` into each package's commit folder (`.../COMMIT` for root or `.../FOLDER/COMMIT` for a subfolder) of only that package's `pado.toml` and `src`: nothing is there that the hash does not cover. So no `.git` has to be removed again, which is hard on Windows.
- **Place:** `System.cache_folder()`, in `pado/packages/github.com/OWNER/REPO/COMMIT`. A fetch goes to another name first and is then renamed, as kept objects do. The folder can be deleted at any time.
- **The same bytes everywhere.** Git on Windows changes line ends, and a `.gitattributes` can do so on any system. The file `info/attributes` of the bare repository wins over both: `* -text -ident -filter -working-tree-encoding`. With `--template=`, `core.symlinks=false` and a `core.hooksPath` that does not exist there are no foreign hooks, filters or links. Tried on Linux with git 2.43 against a repository that sets `eol=crlf` and `ident`: the bytes were those of the commit.
- **Names are checked** before git gets them: the host is `github.com`, owner and repository have only letters, digits, `.`, `-` and `_`, do not start with `-` or `.`, and a version is three numbers with an optional pre-release.
- **From a hook of git:** git sets `GIT_DIR`, `GIT_INDEX_FILE` and others for its hooks, and with these a checkout would write into the index of the user. `pado` takes them away first.
- **Which git:** `pado` looks it up in `PATH` itself. On Windows a search by name can find a `git.exe` in the current folder first.

**No code of a package runs at build time**: no build scripts, no hooks. `comptime` is safe, as it has no input or output. What a package may need later, such as C files to compile, should be data in `pado.toml`.

## Modules of a package

- `use json.value.Json` is the item `Json` of `src/value.pa` in the package `json`. `use json` and `use json.parse` mean `src/lib.pa` and an item in it. After the first name the rule is the one there is.
- In a package, `use value` is its own `src/value.pa`, as now. If a dependency and a file or folder in `src` have the same name, it is an error: no silent choice.
- Only the dependencies in the package's own `pado.toml` have a name in it, not those of its dependencies.
- `src/main.pa` uses its own library as `use lib`, a module like any other.
- Errors show the type as `json.value.Json`, and the path of the file in the cache.

**Visible outside:** what is `pub`, except in modules in a folder `internal`: these only the package itself can `use`. That is Go's rule. It needs no syntax, and the loader checks it.

## One package must not break another

What two modules of one package get, and what two packages get:

| Both have | Modules | Packages |
|---|---|---|
| Traits with the same method, both for `i64` | E0006, even inside the package that only knows its own | A call sees the traits of its package, of its direct dependencies and of std |
| `impl String { pub fn shout }` | E0007 | Such a method on a foreign type is seen only in its own package |
| An impl of a foreign trait for a foreign type | Accepted, only std counts as foreign | E0018 |
| `extern "C"` for one C function with other types | E0038 | Between packages only what the C ABI sees has to agree, so `*u8` and `*Handle` do |
| `@export` of the same name | E0007 | E0007, with the module of the other one. It cannot be allowed |

With several candidates the order is: own package, direct dependencies, std, and in each of them the methods of the type before those of traits. So a new method in a dependency changes no call, as with std. Two direct dependencies with the same method on one type stay ambiguous, but only at a call that is made. The public methods of a type from the package that declares it are always seen, also if that package is no direct dependency.

By the orphan rule only the package of the trait or that of the type can have the impl. As there are no circles, only one of them can know the other, so two packages can never both have it.

## In the compiler

A package is source, not a compiled library. All packages of a program go into one `loader.Program`, and nothing behind the type checker knows about them.

- **Speed of programs:** the same as if all were one program, as it is one. Generic code, inlining and proofs cross packages with no work.
- **Time to build:** each build checks all packages from source. `pado check` of `compiler/` (74,000 lines) takes 0.3 s on a cloud machine with 4 cores, so nothing has to be kept between builds yet.
- **Kept objects** need no change. Their key is the text of the LLVM module, so a new version of a package makes only the modules again whose code changes.
- **Where it is:** `driver/packages.pa` finds the packages of a program, `driver/fetch.pa` has git and the cache, `driver/package_versions.pa` and `driver/lock.pa` what their names say, and `add` in `driver/project.pa` the command. `Module` in `parse/loader.pa` has the number of its package, and names of modules are looked up by package. `Decls.distance` says how far two modules are from each other (own package, needed, std, not seen); `check/decl/lookup.pa` ranks by it, and `coherence.pa` has the orphan rule with it. In a generic body the bounds decide.
- **Names in errors:** a direct dependency is called as in the `pado.toml` of the project, another one as in its own, with a number behind it if the name is taken. Names in the program for LLVM do not depend on it.
- **A folder is one package,** whatever the way to it is, but links in the file system are not followed.

**C libraries.** `@link("sqlite3")` stands next to the `extern "C"` functions and already comes with the source, so `pado.toml` has no second list. Only the folders to look in are a matter of the machine: `-L`, or `[link] dirs` of the project that is built. A dependency with that table is accepted, but its folders are not used. If linking fails, the error names the packages with a `@link`. Compiling C files is not in the first version.

**What std lacks: nothing that holds this up.** `base/sha256.pa` is there, and `System` can start programs, rename, and make folders. What was missing (folders in a folder, a search in `PATH`, output of a program without its errors) is in `compiler/driver/system_*.pa`, as each new name in std is a decision of its own. The TOML reader is a small file in `driver/`. `File` and `Dir` in std stay planned, but nothing here waits for them.

## Jobs

| # | Job | Tests |
|---|---|---|
| 1 | **Projects without dependencies.** TOML reader, search for `pado.toml`, `pado new`, commands without a file, tests of all files in `src`, `[link] dirs` | Reader: right and wrong files. `new`, `build`, `run` and `test` in a new folder; a test in a file that nothing uses runs |
| 2 | **Several packages in one program**, with folders as dependencies. Loader, `use`, `internal`, the table above | Each row of the table; a name that is both; a dependency of a dependency; a circle |
| 3 | **Fetching.** `pado add`, versions, `pado.lock`, the cache | Selection and lock file without git. The rest with git repositories in a temporary folder, no network: moved tag, changed file, CRLF |
| 4 | **JSON as the first package**, from `examples/json`, in a repository of its own, and a page in `docs/guide` | Its own tests; a small program that uses it over the network, by hand |

2 comes before 3, as it has all the risk, and folders are enough to test it. The tests of job 3 tell git itself to look elsewhere for `https://github.com/`, with its setting `insteadOf`; `pado` has no variable for it. Each job builds the compiler with itself.

## Left out

- **A registry, `zip` archives, a solver, build scripts, two versions of one package:** see above.
- **Compiled packages:** they would need a stable format, and generic code needs the source anyway.
- **Copying dependencies into the project:** the cache and the commit are enough. If a repository is deleted, the cache still has it, but a new machine does not.
- **Files for one system only** (`_windows`, `_linux`): only std has them. A program cannot do this today either, and a package that binds an API of the system will want it. Not solved here.

## Decided by J

On 2026-12-30; the rules are in SPEC §2:

1. **The first name of a `use` line may be a dependency:** `use json.value.Json`. A file or folder in `src` with that name too is an error.
2. **The folder `internal` hides modules** from other packages. There is no `pub(package)`.
3. **A call sees only the methods of its own package, its direct dependencies and std.** Methods on foreign types are private to their package.
4. **Two packages may declare the same C function with different pointer types** if the C ABI is the same. In one package E0038 stays as it is.
