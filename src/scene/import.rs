//! Local, bounded asset import. Model dependencies never trigger network requests.
use super::{mesh::Vertex, *};
use crate::render::{decode_image, load_image};
use anyhow::bail;
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::Vec2;
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    path::PathBuf,
};

const MAX_BYTES: usize = 256 * 1024 * 1024;
pub(super) struct Assets<'a> {
    files: Option<&'a crate::AssetMap>,
    root: &'a Path,
    textures: HashMap<PathBuf, Texture>,
    models: HashMap<(PathBuf, u32), Arc<Vec<Part>>>,
    vertices: usize,
    indices: usize,
    pixels: usize,
}

fn local_path(dir: &Path, name: &str, files: Option<&crate::AssetMap>) -> Result<PathBuf> {
    ensure!(
        !name.is_empty() && !name.contains(':') && !Path::new(name).is_absolute(),
        "Only relative paths within the model directory are supported, got {name}"
    );
    if let Some(files) = files {
        return memory_path(&dir.join(name), files);
    }
    let root = dir.canonicalize()?;
    let path = dir
        .join(name)
        .canonicalize()
        .with_context(|| format!("Could not read {name}"))?;
    ensure!(
        path.starts_with(root),
        "Model dependency escapes its directory, {name}"
    );
    Ok(path)
}

// A memory-only compilation never falls through to the local filesystem.
fn memory_path(path: &Path, files: &crate::AssetMap) -> Result<PathBuf> {
    use std::path::Component;
    let mut out = PathBuf::new();
    for item in path.components() {
        match item {
            Component::Normal(c) => out.push(c),
            Component::CurDir => (),
            _ => bail!("Expected a relative asset path, got {}", path.display()),
        }
    }
    ensure!(files.contains_key(&out), "Missing asset {}", out.display());
    Ok(out)
}

fn bytes(path: &Path, files: Option<&crate::AssetMap>) -> Result<Vec<u8>> {
    if let Some(files) = files {
        let data = files
            .get(path)
            .with_context(|| format!("Missing asset {}", path.display()))?;
        ensure!(data.len() <= MAX_BYTES, "Asset exceeds 256 MiB");
        return Ok(data.clone());
    }
    let metadata = fs::metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_BYTES as u64,
        "File is too large or not a regular file, {}",
        path.display()
    );
    Ok(fs::read(path)?)
}

fn uri_bytes(dir: &Path, uri: &str, files: Option<&crate::AssetMap>) -> Result<Vec<u8>> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (prefix, body) = data.split_once(',').context("Malformed data URI")?;
        ensure!(
            prefix.ends_with(";base64"),
            "Only base64 data URIs are supported"
        );
        return Ok(STANDARD.decode(body)?);
    }
    let mut data = Vec::new();
    let mut buf = uri.as_bytes().iter().copied();
    while let Some(c) = buf.next() {
        if c == b'%' {
            let mut hex = || {
                buf.next()
                    .and_then(|b| (b as char).to_digit(16))
                    .context("Invalid URI escape")
            };
            data.push((hex()? * 16 + hex()?) as u8);
        } else {
            data.push(c);
        }
    }
    bytes(&local_path(dir, std::str::from_utf8(&data)?, files)?, files)
}
impl<'a> Assets<'a> {
    pub fn new(root: &'a Path, files: Option<&'a crate::AssetMap>) -> Self {
        Self {
            root,
            files,
            textures: HashMap::new(),
            models: HashMap::new(),
            vertices: 0,
            indices: 0,
            pixels: 0,
        }
    }
    pub fn account(&mut self, m: &Mesh) -> Result<()> {
        self.vertices += m.vertices.len();
        self.indices += m.indices.len();
        ensure!(
            self.vertices <= MAX_VERTICES && self.indices <= MAX_INDICES,
            "Mesh exceeds scene limits"
        );
        Ok(())
    }
    fn image(&mut self, img: RgbaImage) -> Result<Texture> {
        self.pixels += img.as_raw().len();
        ensure!(
            self.pixels <= MAX_BYTES,
            "Decoded scene textures exceed 256 MiB in total"
        );
        Ok(Arc::new(img))
    }
    pub fn texture(&mut self, name: &str) -> Result<Texture> {
        let path = self.root.join(name);
        self.load_texture(match self.files {
            Some(files) => memory_path(&path, files)?,
            None => path,
        })
    }
    fn load_texture(&mut self, path: PathBuf) -> Result<Texture> {
        if let Some(t) = self.textures.get(&path) {
            return Ok(t.clone());
        }
        let decoded = if self.files.is_some() {
            decode_image(
                image::ImageReader::new(Cursor::new(bytes(&path, self.files)?))
                    .with_guessed_format()?,
            )
        } else {
            load_image(&path)
        };
        let tex = self.image(decoded.with_context(|| format!("Texture {}", path.display()))?)?;
        self.textures.insert(path, tex.clone());
        Ok(tex)
    }
    pub fn model(&mut self, name: &str, fit: f32) -> Result<Arc<Vec<Part>>> {
        let path = self.root.join(name);
        let path = if let Some(files) = self.files {
            memory_path(&path, files)?
        } else {
            path.canonicalize()
                .with_context(|| format!("Model {name} not found"))?
        };
        let key = (path.clone(), fit.to_bits());
        if let Some(m) = self.models.get(&key) {
            return Ok(m.clone());
        }
        let dir = path.parent().context("Invalid model path")?;
        let data = bytes(&path, self.files)?;
        let mut parts = match path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "obj" => self.obj(dir, std::str::from_utf8(&data)?),
            "gltf" | "glb" => self.gltf(dir, &data),
            _ => bail!("Provide an .obj, .gltf or .glb model"),
        }
        .with_context(|| format!("Importing {name}"))?;
        ensure!(!parts.is_empty(), "Model has no drawable triangles");
        if fit > 0. {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = -lo;
            for p in &parts {
                for v in &p.mesh.vertices {
                    let point = p.transform.transform_point3(v.p);
                    lo = lo.min(point);
                    hi = hi.max(point);
                }
            }
            let span = (hi - lo).max_element();
            ensure!(
                span > 0. && span.is_finite(),
                "Model bounding box is empty or invalid"
            );
            let center = Mat4::from_scale(Vec3::splat(fit / span))
                * Mat4::from_translation(-(hi + lo) * 0.5);
            for p in &mut parts {
                p.transform = center * p.transform;
            }
        }
        let result = Arc::new(parts);
        self.models.insert(key, result.clone());
        Ok(result)
    }

    fn mtl(
        &mut self,
        dir: &Path,
        src: &str,
        materials: &mut HashMap<String, Material>,
    ) -> Result<()> {
        let mut current = None;
        for s in src.lines() {
            let Some((op, value)) = line(s) else {
                continue;
            };
            if op == "newmtl" {
                current = Some(value);
                materials.insert(
                    value.into(),
                    Material {
                        color: Vec4::ONE,
                        ..Default::default()
                    },
                );
                continue;
            }
            let Some(m) = current.and_then(|name| materials.get_mut(name)) else {
                continue;
            };
            match op {
                "Kd" => m.color = vec3(value)?.extend(m.color.w),
                "Ke" => m.emission = vec3(value)?,
                "d" | "Tr" => {
                    let opacity = number(value)?;
                    m.color.w = if op == "Tr" { 1. - opacity } else { opacity }.clamp(0., 1.);
                    m.blend = m.color.w < 1.;
                }
                "Ns" => m.rough = (2. / (number(value)?.max(0.) + 2.)).sqrt(),
                "Pr" => m.rough = number(value)?.clamp(0., 1.),
                "Pm" => m.metal = number(value)?.clamp(0., 1.),
                "map_Kd" | "norm" | "map_Ke" => {
                    let slot = match op {
                        "map_Kd" => 0,
                        "norm" => 2,
                        _ => 3,
                    };
                    m.maps[slot] = Some(self.load_texture(local_path(dir, value, self.files)?)?);
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn obj(&mut self, dir: &Path, src: &str) -> Result<Vec<Part>> {
        let mut p = Vec::new();
        let mut n = Vec::new();
        let mut uv = Vec::new();
        let mut mats = HashMap::new();
        let mut groups = Vec::new();
        let mut group = ObjGroup::default();
        let mut total = 0;
        for (line_no, s) in src.lines().enumerate() {
            let Some((op, value)) = line(s) else {
                continue;
            };
            match op {
                "v" => {
                    let rgb: Vec<f32> = value
                        .split_whitespace()
                        .skip(3)
                        .take(3)
                        .map(number)
                        .collect::<Result<_>>()?;
                    let c = if let [r, g, b] = rgb[..] {
                        Vec4::new(r, g, b, 1.)
                    } else {
                        Vec4::ONE
                    };
                    p.push((vec3(value)?, c));
                }
                "vn" => n.push(vec3(value)?),
                "vt" => {
                    let mut vals = value.split_whitespace();
                    let u = number(vals.next().context("Empty vt record")?)?;
                    uv.push(Vec2::new(u, 1. - number(vals.next().unwrap_or("0"))?));
                }
                "mtllib" => {
                    let mtl = local_path(dir, value, self.files)?;
                    self.mtl(
                        mtl.parent().unwrap(),
                        std::str::from_utf8(&bytes(&mtl, self.files)?)?,
                        &mut mats,
                    )?;
                }
                "usemtl" => {
                    if !group.indices.is_empty() {
                        groups.push(std::mem::take(&mut group));
                    }
                    group.name = value.into();
                }
                "f" => {
                    let mut face = vec![];
                    for token in value.split_whitespace() {
                        let mut triple = token.split('/');
                        let i = obj_index(triple.next(), p.len())?.with_context(|| {
                            format!("Missing vertex index on line {}", line_no + 1)
                        })?;
                        let j = obj_index(triple.next(), uv.len())?;
                        let k = obj_index(triple.next(), n.len())?;
                        ensure!(triple.next().is_none(), "Malformed OBJ face");
                        let index = group.lookup.entry((i, j, k)).or_insert_with(|| {
                            let mut v = Vertex::new(
                                p[i].0,
                                k.map_or(Vec3::ZERO, |id| n[id]),
                                j.map_or(Vec2::ZERO, |id| uv[id]),
                            );
                            v.color = p[i].1;
                            group.vertices.push(v);
                            group.vertices.len() as u32 - 1
                        });
                        face.push(*index);
                        ensure!(
                            face.len() <= 65536 && group.vertices.len() <= MAX_VERTICES,
                            "OBJ face or mesh is too large"
                        );
                    }
                    ensure!(
                        face.len() >= 3,
                        "An OBJ face requires at least three vertices"
                    );
                    for i in 2..face.len() {
                        group.indices.extend([face[0], face[i - 1], face[i]]);
                        total += 3;
                    }
                }
                _ => {}
            }
            ensure!(
                p.len().max(n.len()).max(uv.len()) <= MAX_VERTICES
                    && total <= MAX_INDICES
                    && groups.len() < MAX_DRAWS,
                "OBJ mesh is too large"
            );
        }
        if !group.indices.is_empty() {
            groups.push(group);
        }
        groups
            .into_iter()
            .map(|g| {
                let mesh = Mesh::new(g.vertices, g.indices)?;
                self.account(&mesh)?;
                let mut part = Part::new(mesh);
                if !g.name.is_empty() {
                    part.material = mats
                        .get(&g.name)
                        .with_context(|| format!("MTL material {} not found", g.name))?
                        .clone();
                }
                Ok(part)
            })
            .collect()
    }

    fn gltf(&mut self, dir: &Path, src: &[u8]) -> Result<Vec<Part>> {
        let gltf::Gltf { document, mut blob } = gltf::Gltf::from_slice(src)?;
        for ext in document.extensions_required() {
            ensure!(
                ext == "KHR_materials_unlit",
                "Unsupported required glTF extension {ext}"
            );
        }
        let mut bufs = vec![];
        let mut total = 0;
        for b in document.buffers() {
            let data = match b.source() {
                gltf::buffer::Source::Bin => blob.take().context("Missing GLB BIN chunk")?,
                gltf::buffer::Source::Uri(uri) => uri_bytes(dir, uri, self.files)?,
            };
            total += data.len();
            ensure!(
                total <= MAX_BYTES && data.len() >= b.length(),
                "glTF buffer exceeds limits or contains incomplete data"
            );
            bufs.push(data);
        }
        for v in document.views() {
            let n = bufs[v.buffer().index()].len();
            ensure!(
                v.offset() <= n && v.length() <= n - v.offset(),
                "glTF buffer view is out of bounds"
            );
        }
        let mut images = vec![];
        for img in document.images() {
            let raw;
            let slice = match img.source() {
                gltf::image::Source::View { view, .. } => {
                    &bufs[view.buffer().index()][view.offset()..][..view.length()]
                }
                gltf::image::Source::Uri { uri, .. } => {
                    raw = uri_bytes(dir, uri, self.files)?;
                    &raw[..]
                }
            };
            let reader = image::ImageReader::new(Cursor::new(slice)).with_guessed_format()?;
            images.push(self.image(decode_image(reader)?)?);
        }
        let mut parts = vec![];
        let mut meshes: HashMap<usize, Vec<Part>> = HashMap::new();
        let mut seen = HashSet::new();
        let scene = document
            .default_scene()
            .or_else(|| document.scenes().next())
            .context("Missing glTF scene")?;
        let mut stack: Vec<_> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
        stack.reverse();
        let mut count = 0;
        while let Some((node, parent)) = stack.pop() {
            ensure!(
                seen.insert(node.index()) && seen.len() <= 65536,
                "The glTF node hierarchy contains a cycle, a duplicate or too many nodes"
            );
            ensure!(
                node.skin().is_none(),
                "Bake skinned models into static meshes before importing"
            );
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            let start = stack.len();
            stack.extend(node.children().map(|n| (n, world)));
            stack[start..].reverse();
            let Some(mesh) = node.mesh() else {
                continue;
            };
            let list = meshes.entry(mesh.index()).or_default();
            if list.is_empty() {
                for primitive in mesh.primitives() {
                    let geometry = read_primitive(&primitive, &bufs)?;
                    self.account(&geometry)?;
                    let material = read_material(primitive.material(), &images)?;
                    list.push(Part {
                        mesh: Arc::new(geometry),
                        material,
                        transform: Mat4::IDENTITY,
                    });
                }
            }
            for mut part in list.iter().cloned() {
                part.transform = world;
                count += part.mesh.indices.len();
                ensure!(
                    parts.len() < MAX_DRAWS && count <= MAX_INDICES,
                    "Too many glTF instances or too much geometry"
                );
                parts.push(part);
            }
        }
        Ok(parts)
    }
}

fn read_material(m: gltf::Material<'_>, images: &[Texture]) -> Result<Material> {
    use gltf::material::AlphaMode;
    let pbr = m.pbr_metallic_roughness();
    let map = |t: gltf::Texture<'_>, uv: u32| -> Result<Texture> {
        ensure!(
            uv == 0,
            "Textures require TEXCOORD_0. Bake additional UV sets into the first set"
        );
        Ok(images[t.source().index()].clone())
    };
    let c = Vec4::from_array(pbr.base_color_factor());
    let cutoff = match m.alpha_mode() {
        AlphaMode::Opaque => -1.,
        AlphaMode::Mask => match m.alpha_cutoff().unwrap_or(0.5) {
            0.0 => -1.0,
            v => v,
        },
        AlphaMode::Blend => 0.,
    };
    let material = Material {
        color: to_srgb(c.truncate()).extend(c.w),
        metal: pbr.metallic_factor(),
        rough: pbr.roughness_factor(),
        emission: m.emissive_factor().into(),
        unlit: m.unlit(),
        blend: m.alpha_mode() == AlphaMode::Blend,
        cutoff,
        normal_scale: m.normal_texture().map_or(1., |t| t.scale()),
        occlusion: m.occlusion_texture().map_or(1., |t| t.strength()),
        maps: [
            pbr.base_color_texture()
                .map(|t| map(t.texture(), t.tex_coord()))
                .transpose()?,
            pbr.metallic_roughness_texture()
                .map(|t| map(t.texture(), t.tex_coord()))
                .transpose()?,
            m.normal_texture()
                .map(|t| map(t.texture(), t.tex_coord()))
                .transpose()?,
            m.emissive_texture()
                .map(|t| map(t.texture(), t.tex_coord()))
                .transpose()?,
            m.occlusion_texture()
                .map(|t| map(t.texture(), t.tex_coord()))
                .transpose()?,
        ],
    };
    ensure!(
        material.color.is_finite()
            && material.emission.is_finite()
            && [
                material.normal_scale,
                material.occlusion,
                material.metal,
                material.rough,
                material.cutoff
            ]
            .iter()
            .all(|v| v.is_finite()),
        "Invalid glTF material parameters"
    );
    Ok(material)
}

fn read_primitive(p: &gltf::Primitive<'_>, bufs: &[Vec<u8>]) -> Result<Mesh> {
    use gltf::{
        accessor::{DataType as D, Dimensions as L},
        mesh::{Mode, Semantic},
    };
    let count = p
        .get(&Semantic::Positions)
        .context("Missing glTF primitive positions")?
        .count();
    ensure!(
        (1..=MAX_VERTICES).contains(&count),
        "Invalid glTF vertex count"
    );
    let validate = |a: &gltf::Accessor<'_>| -> Result<()> {
        ensure!(
            a.sparse().is_none(),
            "Only dense glTF accessors are supported"
        );
        let view = a.view().context("glTF accessor has no bufferView")?;
        let stride = view.stride().unwrap_or(a.size());
        ensure!(
            (a.size()..=252).contains(&stride)
                && a.offset() <= view.length()
                && (1..=MAX_INDICES).contains(&a.count())
                && stride * (a.count() - 1) + a.size() <= view.length() - a.offset(),
            "glTF accessor exceeds its buffer view"
        );
        Ok(())
    };
    for (s, a) in p.attributes() {
        validate(&a)?;
        ensure!(a.count() == count, "Mismatched glTF attribute lengths");
        let format = (a.data_type(), a.dimensions());
        let ok = match s {
            Semantic::Normals | Semantic::Positions => format == (D::F32, L::Vec3),
            Semantic::Tangents => format == (D::F32, L::Vec4),
            Semantic::Colors(0) => matches!(format, (D::F32 | D::U8 | D::U16, L::Vec3 | L::Vec4)),
            Semantic::TexCoords(0) => matches!(format, (D::F32 | D::U8 | D::U16, L::Vec2)),
            _ => true,
        };
        ensure!(ok, "Unsupported format for glTF vertex attribute {s:?}");
    }
    if let Some(a) = p.indices() {
        validate(&a)?;
        ensure!(
            matches!(a.data_type(), D::U32 | D::U16 | D::U8) && a.dimensions() == L::Scalar,
            "Unsupported glTF index format"
        );
    }
    let reader = p.reader(|b| Some(&bufs[b.index()]));
    let mut vertices: Vec<_> = reader
        .read_positions()
        .context("Could not read glTF vertex positions")?
        .map(|p| Vertex::new(p.into(), Vec3::ZERO, Vec2::ZERO))
        .collect();
    if let Some(seq) = reader.read_normals() {
        for (v, n) in vertices.iter_mut().zip(seq) {
            v.n = n.into();
        }
    }
    if let Some(seq) = reader.read_tangents() {
        for (v, t) in vertices.iter_mut().zip(seq) {
            v.tangent = t.into();
        }
    }
    if let Some(seq) = reader.read_colors(0) {
        for (v, c) in vertices.iter_mut().zip(seq.into_rgba_f32()) {
            v.color = c.into();
        }
    }
    if let Some(seq) = reader.read_tex_coords(0) {
        for (v, t) in vertices.iter_mut().zip(seq.into_f32()) {
            v.uv = t.into();
        }
    }
    let mut indices: Vec<u32> = match reader.read_indices() {
        Some(seq) => seq.into_u32().collect(),
        None => (0..count as u32).collect(),
    };
    match p.mode() {
        Mode::Triangles => {}
        Mode::TriangleStrip | Mode::TriangleFan => {
            ensure!(
                indices.len() <= MAX_INDICES / 3,
                "glTF primitive is too large"
            );
            let src = std::mem::take(&mut indices);
            for i in 2..src.len() {
                let a = if p.mode() == Mode::TriangleFan {
                    0
                } else {
                    i - 2
                };
                let tri = if p.mode() == Mode::TriangleStrip && i % 2 != 0 {
                    [src[i - 1], src[a], src[i]]
                } else {
                    [src[a], src[i - 1], src[i]]
                };
                indices.extend(tri);
            }
        }
        _ => bail!("Only glTF triangles, triangle strips and triangle fans are supported"),
    }
    Mesh::new(vertices, indices)
}

#[derive(Default)]
struct ObjGroup {
    name: String,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    lookup: HashMap<(usize, Option<usize>, Option<usize>), u32>,
}

fn line(text: &str) -> Option<(&str, &str)> {
    let text = text.split('#').next()?.trim();
    let (name, value) = text.split_once(char::is_whitespace)?;
    Some((name, value.trim()))
}
fn number(s: &str) -> Result<f32> {
    let v = s.parse::<f32>()?;
    ensure!(v.is_finite(), "Model values must be finite");
    Ok(v)
}
fn vec3(s: &str) -> Result<Vec3> {
    let mut it = s.split_whitespace();
    let mut next = || number(it.next().context("Expected three components")?);
    Ok(Vec3::new(next()?, next()?, next()?))
}
fn obj_index(s: Option<&str>, len: usize) -> Result<Option<usize>> {
    let Some(text) = s.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let n = text.parse::<i64>()?;
    let index = if n > 0 { n - 1 } else { (len as i64) + n };
    ensure!(
        index >= 0 && index < len as i64,
        "OBJ index {text} is out of bounds"
    );
    Ok(Some(index as usize))
}
