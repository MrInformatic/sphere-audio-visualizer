use wesl::{
    resolver::{FileResolver, Router, VirtualResolver},
    syntax::{ModulePath, PathOrigin},
    CompileOptions,
};
use wgpu::{Device, ShaderModule, ShaderModuleDescriptor, ShaderSource};

use crate::utils::asset_path;

/// Loads `assets/shaders/<name>.wesl`, which can import the WGSL code
/// `generated.1` as the module `package::<generated.0>`
///
/// # Panics
///
/// Panics with the diagnostics of the compiler if the shader is invalid.
pub fn load_shader(device: &Device, name: &str, generated: (&str, &str)) -> ShaderModule {
    let module_path = |name: &str| ModulePath::new(PathOrigin::Absolute, vec![name.to_owned()]);

    let mut generated_resolver = VirtualResolver::new();
    generated_resolver.add_module(ModulePath::new_root(), generated.1.to_owned().into());
    let mut resolver = Router::new();
    resolver.mount_resolver(module_path(generated.0), generated_resolver);
    resolver.mount_fallback_resolver(FileResolver::new(asset_path("shaders")));

    let shader = wesl::compile(&module_path(name), &CompileOptions::default(), &resolver)
        .unwrap_or_else(|error| panic!("failed to compile {name}.wesl:\n{error}"));

    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(name),
        source: ShaderSource::Wgsl(shader.to_string().into()),
    })
}
