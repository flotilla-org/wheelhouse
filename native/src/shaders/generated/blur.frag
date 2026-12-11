#version 330

struct _Array_std140_vector_float_4_32
{
    vec4 data[32];
};

layout(std140) uniform BlurUniforms_std140
{
    vec4 rect;
    vec4 corner_radii;
    vec2 direction;
    vec2 viewport_size;
    uint blur_count;
    float texcoord_flip_y;
    float lens;
    float lens_bezel;
    _Array_std140_vector_float_4_32 kernel;
    vec4 glass_tint;
    vec4 glass_rim;
    vec4 glass_tone;
} u;

uniform sampler2D SPIRV_Cross_Combinedt_stages_stage;

#ifdef GL_ARB_shader_draw_parameters
#define SPIRV_Cross_BaseVertex gl_BaseVertexARB
#else
uniform int SPIRV_Cross_BaseVertex;
#endif
in vec2 v0;
in vec2 v1;
flat in vec2 v3;
in float v2;
layout(location = 0) out vec4 entryPointParam_fs_main;

// PROTOTYPE (#910), hand-written: slangc was not to hand. Mirrors blur.slang.
// v0 texcoord, v1 position from the rect's centre (points), v2 corner radius,
// v3 the rect's half size less 2.
void main()
{
    vec2 uv = v0;
    float rim = 0.0;
    if (u.direction.y != 0.0 && u.lens != 0.0)
    {
        vec2 q = (abs(v1) - v3) + vec2(v2);
        float sd = (length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0)) - v2;
        float t = clamp(1.0 + sd / max(u.lens_bezel, 1.0), 0.0, 1.0);
        float bend = 1.0 - sqrt(max(1.0 - t * t, 0.0));
        vec2 g = (q.x > 0.0 || q.y > 0.0) ? normalize(max(q, vec2(0.0)) + vec2(1e-6)) : ((q.x > q.y) ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
        vec2 n = sign(v1) * g;
        vec2 off = (-n * bend * u.lens) / u.viewport_size;
        if (u.texcoord_flip_y > 0.5)
        {
            off.y = -off.y;
        }
        uv += off;
        float w = max(u.glass_rim.y, 0.5);
        float edge = clamp((sd + w) / w, 0.0, 1.0);
        edge = edge * edge * (3.0 - 2.0 * edge);
        vec2 l = vec2(cos(u.glass_rim.z), sin(u.glass_rim.z));
        float facing = dot(n, l) * dot(n, l);
        rim = u.glass_rim.x * edge * facing;
    }
    uint i = 1u;
    vec3 color = texture(SPIRV_Cross_Combinedt_stages_stage, uv).xyz * u.kernel.data[0].x;
    for (;;)
    {
        if (!(i < u.blur_count))
        {
            break;
        }
        uint k = i;
        vec2 offset = u.direction * u.kernel.data[k].y;
        i++;
        color = (color + (texture(SPIRV_Cross_Combinedt_stages_stage, uv - offset).xyz * u.kernel.data[k].x)) + (texture(SPIRV_Cross_Combinedt_stages_stage, uv + offset).xyz * u.kernel.data[k].x);
        continue;
    }
    bool drop;
    if (u.direction.y != 0.0)
    {
        drop = (1.0 - smoothstep(0.0, 2.0, length(max((abs(v1) - v3) + vec2(v2), vec2(0.0))) - v2)) < 0.89999997615814208984375;
    }
    else
    {
        drop = false;
    }
    if (drop)
    {
        discard;
    }
    if (u.direction.y != 0.0 && u.lens != 0.0)
    {
        float grey_level = dot(color, vec3(0.2126, 0.7152, 0.0722));
        color = (vec3(grey_level) + (color - vec3(grey_level)) * u.glass_tone.y) * u.glass_tone.x;
    }
    color += vec3(rim);
    if (u.direction.y != 0.0 && u.lens != 0.0)
    {
        // Mean luminance under the pill, from 8 taps along its middle.
        vec2 c = (u.rect.xy + u.rect.zw) * 0.5;
        float span = (u.rect.z - u.rect.x) - (u.rect.w - u.rect.y);
        float lum = 0.0;
        for (int k = 0; k < 8; k++)
        {
            vec2 p = vec2(c.x + ((float(k) + 0.5) / 8.0 - 0.5) * span, c.y) / u.viewport_size;
            if (u.texcoord_flip_y > 0.5)
            {
                p.y = 1.0 - p.y;
            }
            lum += dot(texture(SPIRV_Cross_Combinedt_stages_stage, p).xyz, vec3(0.2126, 0.7152, 0.0722));
        }
        lum *= 0.125;
        float a = clamp(u.glass_tint.x + u.glass_tint.y * lum, 0.0, 1.0);
        float g = clamp(u.glass_tint.z + u.glass_tint.w * lum, 0.0, 1.0);
        color = mix(color, vec3(g), a);
    }
    entryPointParam_fs_main = vec4(color, 1.0);
}

