// Compile once when building the application's pipeline cache.
inline id<MTLFunction> make_function(id<MTLDevice> device, const Shader& shader, NSError** error) {
    NSString *source = [[NSString alloc] initWithBytes:shader.code length:shader.bytes encoding:NSUTF8StringEncoding];
    id<MTLLibrary> library = [device newLibraryWithSource:source options:nil error:error];
    return [library newFunctionWithName:[NSString stringWithUTF8String:shader.entry]];
}
