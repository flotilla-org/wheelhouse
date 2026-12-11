// Separable Gaussian blur of the stage inside a rounded rect, in two passes:
// horizontal (stage -> scratch) then vertical (scratch -> stage). The kernel
// folds each pair of taps into one bilinear sample, so the sampler must be
// linear. The horizontal pass covers the vertical pass's whole input
// footprint (the caller widens its rect); only the vertical pass masks to
// the rounded rect, since masked scratch pixels would be stale inputs.
import common;

struct BlurUniforms
{
  float4 rect;         // x0, y0, x1, y1 in the pass's points
  float4 corner_radii; // 00, 01, 10, 11
  float2 direction;    // one texel along the pass's axis, in uv
  float2 viewport_size;
  uint blur_count;     // kernel entries in use, centre included
  float texcoord_flip_y; // 1 where the stage is stored bottom-up (OpenGL)
  float lens;          // PROTOTYPE (#910): points the edge band pulls the backdrop in; 0 is a plain blur
  float lens_bezel;    // that band's width in points
  float4 kernel[32];   // x: weight, y: offset in texels
  float4 glass_tint;   // PROTOTYPE (#910): alpha, alpha per mean luminance, grey, grey per mean luminance
  float4 glass_rim;    // strength, width in points, light angle
  float4 glass_tone;   // brightness gain, saturation
}

ConstantBuffer<BlurUniforms> u;
Texture2D t_stage;
SamplerState s_stage;

struct V2P
{
  float4 position : SV_Position;
  float2 texcoord : TEXCOORD0;
  float2 sdf_sample_pos : TEXCOORD1;
  float corner_radius : TEXCOORD2;
  nointerpolation float2 rect_half_size : TEXCOORD3;
}

[shader("vertex")]
V2P vs_main(uint vid : SV_VertexID)
{
  float2 pct = corner_pct(vid);
  float2 p = float2(lerp(u.rect.x, u.rect.z, pct.x), lerp(u.rect.y, u.rect.w, pct.y));
  float radii[4] = { u.corner_radii.y, u.corner_radii.x, u.corner_radii.w, u.corner_radii.z };
  float2 half_size = (u.rect.zw - u.rect.xy) * 0.5;

  float2 texcoord = p / u.viewport_size;
  if(u.texcoord_flip_y > 0.5)
  {
    texcoord.y = 1.0 - texcoord.y;
  }

  V2P out;
  out.position = ndc_from_points(p, u.viewport_size);
  out.texcoord = texcoord;
  out.sdf_sample_pos = (2.0 * pct - 1.0) * half_size;
  out.corner_radius = radii[vid];
  out.rect_half_size = half_size - 2.0;
  return out;
}

[shader("fragment")]
float4 fs_main(V2P in) : SV_Target
{
  // PROTOTYPE (#910): liquid glass bends the vertical pass's read inwards
  // across the edge band, then adds a rim lit from the top left.
  float2 uv = in.texcoord;
  float rim = 0.0;
  if(u.direction.y != 0.0 && u.lens != 0.0)
  {
    float2 q = abs(in.sdf_sample_pos) - in.rect_half_size + in.corner_radius;
    float sd = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - in.corner_radius;
    float t = saturate(1.0 + sd / max(u.lens_bezel, 1.0));
    float bend = 1.0 - sqrt(max(1.0 - t * t, 0.0));
    float2 g = (q.x > 0.0 || q.y > 0.0) ? normalize(max(q, 0.0) + 1e-6) : (q.x > q.y ? float2(1, 0) : float2(0, 1));
    float2 n = sign(in.sdf_sample_pos) * g;
    float2 off = -n * bend * u.lens / u.viewport_size;
    if(u.texcoord_flip_y > 0.5)
    {
      off.y = -off.y;
    }
    uv += off;
    float w = max(u.glass_rim.y, 0.5);
    float edge = smoothstep(0.0, 1.0, saturate((sd + w) / w));
    float2 l = float2(cos(u.glass_rim.z), sin(u.glass_rim.z));
    rim = u.glass_rim.x * edge * dot(n, l) * dot(n, l);
  }
  float3 color = u.kernel[0].x * t_stage.Sample(s_stage, uv).rgb;
  for(uint i = 1; i < u.blur_count; i += 1)
  {
    float weight = u.kernel[i].x;
    float2 offset = u.kernel[i].y * u.direction;
    color += weight * t_stage.Sample(s_stage, uv - offset).rgb;
    color += weight * t_stage.Sample(s_stage, uv + offset).rgb;
  }
  float corner_t = 1.0 - smoothstep(0.0, 2.0, rect_sdf(in.sdf_sample_pos, in.rect_half_size, in.corner_radius));
  if(u.direction.y != 0.0 && corner_t < 0.9)
  {
    discard;
  }
  if(u.direction.y != 0.0 && u.lens != 0.0)
  {
    float grey_level = dot(color, float3(0.2126, 0.7152, 0.0722));
    color = (grey_level + (color - grey_level) * u.glass_tone.y) * u.glass_tone.x;
  }
  color += rim;
  if(u.direction.y != 0.0 && u.lens != 0.0)
  {
    // Mean luminance under the pill, from 8 taps along its middle.
    float2 c = (u.rect.xy + u.rect.zw) * 0.5;
    float span = (u.rect.z - u.rect.x) - (u.rect.w - u.rect.y);
    float lum = 0.0;
    for(int k = 0; k < 8; k += 1)
    {
      float2 p = float2(c.x + ((k + 0.5) / 8.0 - 0.5) * span, c.y) / u.viewport_size;
      if(u.texcoord_flip_y > 0.5) { p.y = 1.0 - p.y; }
      lum += dot(t_stage.Sample(s_stage, p).rgb, float3(0.2126, 0.7152, 0.0722));
    }
    lum *= 0.125;
    float a = saturate(u.glass_tint.x + u.glass_tint.y * lum);
    float g = saturate(u.glass_tint.z + u.glass_tint.w * lum);
    color = lerp(color, float3(g, g, g), a);
  }
  return float4(color, 1.0);
}
