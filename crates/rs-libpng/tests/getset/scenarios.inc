#define SCEN(n) static void n(png_structp p, png_infop info)

static png_text mk_text(int comp, const char *key, const char *text, const char *lang, const char *lang_key)
{
   png_text t; memset(&t, 0, sizeof t);
   t.compression = comp; t.key = (png_charp)key; t.text = (png_charp)text;
   t.lang = (png_charp)lang; t.lang_key = (png_charp)lang_key;
   return t;
}

SCEN(s_ihdr_ok)
{
   png_set_IHDR(p, info, 10, 5, 8, PNG_COLOR_TYPE_RGB_ALPHA, 0, 0, 0);
   png_set_IHDR(p, info, 7, 3, 4, PNG_COLOR_TYPE_GRAY, PNG_INTERLACE_ADAM7, 0, 0);
}
SCEN(s_ihdr_bad_depth) { png_set_IHDR(p, info, 10, 5, 3, PNG_COLOR_TYPE_RGB, 0, 0, 0); }
SCEN(s_ihdr_bad_zero) { png_set_IHDR(p, info, 0, 5, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0); }
SCEN(s_ihdr_wide) { png_set_IHDR(p, info, 0x7fffffffU, 5, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0); }
SCEN(s_ihdr_filter) { png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_GRAY, 0, 1, 1); }

SCEN(s_plte_ok)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_uint_16 hist[3] = {10, 20, 30};
   png_byte alpha[2] = {0x80, 0x40};
   png_color_16 bk = {0, 1, 2, 3, 4};
   png_color_8 sb = {1, 2, 3, 4, 5};
   png_color_16 tc = {0, 0, 0, 0, 0};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_PLTE(p, info, pal, 3);
   png_set_hIST(p, info, hist);
   png_set_tRNS(p, info, alpha, 2, &tc);
   png_set_bKGD(p, info, &bk);
   png_set_sBIT(p, info, &sb);
}
SCEN(s_plte_replace)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_color pal2[2] = {{11,12,13},{14,15,16}};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_PLTE(p, info, pal, 3);
   png_set_PLTE(p, info, pal2, 2);
}
SCEN(s_plte_too_long_palette_type)
{
   png_color pal[5] = {{1,2,3},{4,5,6},{7,8,9},{1,1,1},{2,2,2}};
   png_set_IHDR(p, info, 4, 4, 2, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_PLTE(p, info, pal, 5);
}
SCEN(s_plte_too_long_rgb)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0);
   png_set_PLTE(p, info, pal, 300);
   png_set_PLTE(p, info, pal, -1);
   png_set_PLTE(p, info, pal, 3);
}
SCEN(s_plte_zero)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0);
   png_set_PLTE(p, info, pal, 0);
}
SCEN(s_plte_zero_mng)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0);
   png_permit_mng_features(p, PNG_FLAG_MNG_EMPTY_PLTE);
   png_set_PLTE(p, info, pal, 0);
}
SCEN(s_plte_null)
{
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_RGB, 0, 0, 0);
   png_set_PLTE(p, info, NULL, 3);
}
SCEN(s_hist_bad)
{
   png_uint_16 hist[3] = {10, 20, 30};
   png_set_hIST(p, info, hist);
}
SCEN(s_hist_failalloc)
{
   png_color pal[3] = {{1,2,3},{4,5,6},{7,8,9}};
   png_uint_16 hist[3] = {10, 20, 30};
   g_limit = (size_t)-1;
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_PLTE(p, info, pal, 3);
   g_limit = 100;
   png_set_hIST(p, info, hist);
}
SCEN(s_trns_gray_range)
{
   png_color_16 tc = {0, 0, 0, 0, 5};
   png_set_IHDR(p, info, 4, 4, 2, PNG_COLOR_TYPE_GRAY, 0, 0, 0);
   png_set_tRNS(p, info, NULL, 0, &tc);
}
SCEN(s_trns_rgb_range)
{
   png_color_16 tc = {0, 5, 1, 1, 0};
   png_set_IHDR(p, info, 4, 4, 2, PNG_COLOR_TYPE_RGB, 0, 0, 0);
   png_set_tRNS(p, info, NULL, 3, &tc);
}
SCEN(s_trns_alpha_too_many)
{
   png_byte alpha[300]; png_color_16 tc = {0, 0, 0, 0, 0}; int k;
   for (k = 0; k < 300; ++k) alpha[k] = (png_byte)k;
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_tRNS(p, info, alpha, 300, &tc);
   png_set_tRNS(p, info, alpha, 256, NULL);
   png_set_tRNS(p, info, alpha, 0, NULL);
}
SCEN(s_trns_replace)
{
   png_byte alpha[4] = {1, 2, 3, 4}; png_byte alpha2[1] = {9};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_tRNS(p, info, alpha, 4, NULL);
   png_set_tRNS(p, info, alpha2, 1, NULL);
}
SCEN(s_trns_failalloc)
{
   png_byte alpha[4] = {1, 2, 3, 4};
   png_set_IHDR(p, info, 4, 4, 8, PNG_COLOR_TYPE_PALETTE, 0, 0, 0);
   png_set_tRNS(p, info, alpha, 4, NULL);
}

SCEN(s_text_basic)
{
   png_text t[8];
   t[0] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title", "Hello", NULL, NULL);
   t[1] = mk_text(PNG_TEXT_COMPRESSION_zTXt, "Comment", "zipped", NULL, NULL);
   t[2] = mk_text(PNG_ITXT_COMPRESSION_NONE, "Author", "Marc", "en-GB", "Verfasser");
   t[3] = mk_text(PNG_ITXT_COMPRESSION_zTXt, "Source", "xyz", NULL, NULL);
   t[4] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Empty", "", NULL, NULL);
   t[5] = mk_text(PNG_ITXT_COMPRESSION_NONE, "EmptyI", NULL, "de", "k");
   t[6] = mk_text(PNG_TEXT_COMPRESSION_NONE, "A\0B", "t\0x", NULL, NULL);
   t[7] = mk_text(PNG_TEXT_COMPRESSION_NONE, NULL, "nokey", NULL, NULL);
   png_set_text(p, info, t, 8);
}
SCEN(s_text_bad_comp_low)
{
   png_text t[2];
   t[0] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Ok", "fine", NULL, NULL);
   t[1] = mk_text(PNG_TEXT_COMPRESSION_zTXt_WR, "Bad", "range", NULL, NULL);
   png_set_text(p, info, t, 2);
}
SCEN(s_text_bad_comp_high)
{
   png_text t[2];
   t[0] = mk_text(3, "Bad", "range", NULL, NULL);
   t[1] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Ok", "fine", NULL, NULL);
   png_set_text(p, info, t, 2);
}
SCEN(s_text_many)
{
   png_text t[20]; char keys[20][8]; int k;
   for (k = 0; k < 20; ++k)
   {
      keys[k][0] = 'K'; keys[k][1] = (char)('a' + k); keys[k][2] = 0;
      t[k] = mk_text(k & 1 ? PNG_TEXT_COMPRESSION_zTXt : PNG_TEXT_COMPRESSION_NONE, keys[k], "v", NULL, NULL);
   }
   png_set_text(p, info, t, 3);
   png_set_text(p, info, t + 3, 3);
   png_set_text(p, info, t + 6, 14);
   png_set_text(p, info, t, 1);
   png_set_text(p, info, t, 20);
}
SCEN(s_text_none)
{
   png_text t[1];
   t[0] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title", "Hello", NULL, NULL);
   png_set_text(p, info, t, 0);
   png_set_text(p, info, NULL, 1);
   png_set_text(p, info, t, -3);
}
SCEN(s_text_failalloc_array)
{
   png_text t[2];
   t[0] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title", "Hello", NULL, NULL);
   t[1] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title2", "Hello2", NULL, NULL);
   png_set_text(p, info, t, 2);
}
SCEN(s_text_failalloc_item)
{
   static char big[601];
   png_text t[2];
   memset(big, 'x', 600); big[600] = 0;
   t[0] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title", "Hello", NULL, NULL);
   t[1] = mk_text(PNG_TEXT_COMPRESSION_NONE, "Title2", big, NULL, NULL);
   png_set_text(p, info, t, 2);
}

SCEN(s_splt)
{
   png_sPLT_entry e1[2] = {{1,2,3,4,5},{6,7,8,9,10}};
   png_sPLT_entry e2[1] = {{100,200,300,400,500}};
   png_sPLT_t s[2];
   s[0].name = (png_charp)"first"; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 2;
   s[1].name = (png_charp)"second"; s[1].depth = 16; s[1].entries = e2; s[1].nentries = 1;
   png_set_sPLT(p, info, s, 2);
   png_set_sPLT(p, info, s, 1);
}
SCEN(s_splt_invalid_name)
{
   png_sPLT_entry e1[2] = {{1,2,3,4,5},{6,7,8,9,10}};
   png_sPLT_t s[3];
   s[0].name = NULL; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 2;
   s[1].name = (png_charp)"second"; s[1].depth = 8; s[1].entries = e1; s[1].nentries = 2;
   s[2].name = (png_charp)"third"; s[2].depth = 8; s[2].entries = e1; s[2].nentries = 2;
   png_set_sPLT(p, info, s, 3);
}
SCEN(s_splt_invalid_entries)
{
   png_sPLT_entry e1[2] = {{1,2,3,4,5},{6,7,8,9,10}};
   png_sPLT_t s[2];
   s[0].name = (png_charp)"first"; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 2;
   s[1].name = (png_charp)"second"; s[1].depth = 8; s[1].entries = NULL; s[1].nentries = 2;
   png_set_sPLT(p, info, s, 2);
}
SCEN(s_splt_zero_entries)
{
   png_sPLT_entry e1[2] = {{1,2,3,4,5},{6,7,8,9,10}};
   png_sPLT_t s[2];
   s[0].name = (png_charp)"first"; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 2;
   s[1].name = (png_charp)"second"; s[1].depth = 8; s[1].entries = e1; s[1].nentries = 0;
   png_set_sPLT(p, info, s, 2);
}
SCEN(s_splt_failalloc)
{
   static char big[101];
   png_sPLT_entry e1[2] = {{1,2,3,4,5},{6,7,8,9,10}};
   png_sPLT_t s[2];
   memset(big, 'n', 100); big[100] = 0;
   s[0].name = (png_charp)"first"; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 2;
   s[1].name = big; s[1].depth = 8; s[1].entries = e1; s[1].nentries = 2;
   png_set_sPLT(p, info, s, 2);
}
SCEN(s_splt_failalloc_entries)
{
   png_sPLT_entry e1[12] = {{1,2,3,4,5},{6,7,8,9,10},{1,1,1,1,1},{2,2,2,2,2}};
   png_sPLT_t s[2];
   s[0].name = (png_charp)"first"; s[0].depth = 8; s[0].entries = e1; s[0].nentries = 1;
   s[1].name = (png_charp)"second"; s[1].depth = 8; s[1].entries = e1; s[1].nentries = 12;
   png_set_sPLT(p, info, s, 2);
}

static png_unknown_chunk mk_unk(const char *name, const void *data, size_t size, int loc)
{
   png_unknown_chunk u; memset(&u, 0, sizeof u);
   memcpy(u.name, name, 4); u.name[4] = 0;
   u.data = (png_bytep)data; u.size = size; u.location = (png_byte)loc;
   return u;
}
SCEN(s_unknown_locations)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[5];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   u[1] = mk_unk("efGh", d, 0, PNG_AFTER_IDAT);
   u[2] = mk_unk("ijKl", d, 2, PNG_HAVE_IHDR | PNG_HAVE_PLTE);
   u[3] = mk_unk("mnOp", d, 1, PNG_HAVE_PLTE | PNG_AFTER_IDAT | 0x80);
   u[4] = mk_unk("qrSt", d, 1, PNG_HAVE_IDAT);
   png_set_unknown_chunks(p, info, u, 5);
}
SCEN(s_unknown_zero_loc)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[1];
   u[0] = mk_unk("abCd", d, 3, 0);
   png_set_unknown_chunks(p, info, u, 1);
}
SCEN(s_unknown_zero_loc_benign)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[1];
   u[0] = mk_unk("abCd", d, 3, 0);
   png_set_benign_errors(p, 1);
   png_set_unknown_chunks(p, info, u, 1);
}
SCEN(s_unknown_zero_loc_mode)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[1];
   u[0] = mk_unk("abCd", d, 3, 0);
   p->mode |= PNG_HAVE_IHDR | PNG_HAVE_PLTE | PNG_HAVE_IDAT | PNG_AFTER_IDAT;
   png_set_benign_errors(p, 1);
   png_set_unknown_chunks(p, info, u, 1);
}
SCEN(s_unknown_failalloc)
{
   png_byte d[130] = {1, 2, 3};
   png_unknown_chunk u[3];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   u[1] = mk_unk("efGh", d, 120, PNG_HAVE_IHDR);
   u[2] = mk_unk("ijKl", d, 5, PNG_HAVE_IHDR);
   png_set_unknown_chunks(p, info, u, 3);
}
SCEN(s_unknown_failalloc_array)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[3];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   u[1] = mk_unk("efGh", d, 3, PNG_HAVE_IHDR);
   u[2] = mk_unk("ijKl", d, 3, PNG_HAVE_IHDR);
   png_set_unknown_chunks(p, info, u, 3);
}
SCEN(s_unknown_chunk_location)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[2];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   u[1] = mk_unk("efGh", d, 3, PNG_HAVE_IHDR);
   png_set_unknown_chunks(p, info, u, 2);
   png_set_unknown_chunk_location(p, info, 0, PNG_AFTER_IDAT);
   png_set_unknown_chunk_location(p, info, 5, PNG_AFTER_IDAT);
   png_set_unknown_chunk_location(p, info, -1, PNG_AFTER_IDAT);
   png_set_unknown_chunk_location(p, info, 1, PNG_HAVE_IHDR | PNG_HAVE_PLTE);
}
SCEN(s_unknown_chunk_location_bad)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[2];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   u[1] = mk_unk("efGh", d, 3, PNG_HAVE_IHDR);
   png_set_unknown_chunks(p, info, u, 2);
   png_set_benign_errors(p, 1);
   png_set_unknown_chunk_location(p, info, 0, 0);
   png_set_unknown_chunk_location(p, info, 1, PNG_HAVE_IDAT);
   png_set_unknown_chunk_location(p, info, 1, 0x40);
}
SCEN(s_unknown_chunk_location_bad_err)
{
   png_byte d[3] = {1, 2, 3};
   png_unknown_chunk u[1];
   u[0] = mk_unk("abCd", d, 3, PNG_HAVE_IHDR);
   png_set_unknown_chunks(p, info, u, 1);
   png_set_unknown_chunk_location(p, info, 0, 0);
}

SCEN(s_keep_unknown)
{
   png_byte two[10] = {'a','b','C','d',0, 'e','f','G','h',0};
   png_byte one[5] = {'a','b','C','d',0};
   png_byte three[15] = {'x','y','Z','w',0, 'e','f','G','h',0, 'n','e','W','1',0};
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, two, 2);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_NEVER, one, 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_IF_SAFE, three, 3);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, one, 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, two, 2);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, three, 3);
}
SCEN(s_keep_unknown_default_only)
{
   png_byte one[5] = {'a','b','C','d',0};
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, one, 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, NULL, 0);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, NULL, 0);
}
SCEN(s_keep_unknown_all)
{
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_NEVER, NULL, -1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, (png_const_bytep)"bKGD", 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_AS_DEFAULT, NULL, -1);
}
SCEN(s_keep_unknown_bad)
{
   png_byte one[5] = {'a','b','C','d',0};
   png_set_keep_unknown_chunks(p, 9, one, 1);
   png_set_keep_unknown_chunks(p, -1, one, 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, NULL, 2);
}
SCEN(s_keep_unknown_bad_benign)
{
   png_byte one[5] = {'a','b','C','d',0};
   png_set_benign_errors(p, 1);
   png_set_keep_unknown_chunks(p, 9, one, 1);
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, NULL, 2);
}
SCEN(s_keep_unknown_failalloc)
{
   png_byte two[10] = {'a','b','C','d',0, 'e','f','G','h',0};
   png_set_keep_unknown_chunks(p, PNG_HANDLE_CHUNK_ALWAYS, two, 2);
}

SCEN(s_limits)
{
   png_set_user_limits(p, 123, 456);
   png_set_chunk_cache_max(p, 7);
   png_set_chunk_malloc_max(p, 99999);
   png_set_chunk_malloc_max(p, 0);
   png_set_check_for_invalid_index(p, 1);
   png_set_check_for_invalid_index(p, 0);
   png_set_check_for_invalid_index(p, 5);
   png_set_check_for_invalid_index(p, -5);
}
SCEN(s_benign)
{
   png_set_benign_errors(p, 1);
   png_set_benign_errors(p, 0);
   png_set_benign_errors(p, 7);
}
SCEN(s_invalid_mask)
{
   png_color_16 bk = {0, 1, 2, 3, 4};
   png_set_bKGD(p, info, &bk);
   png_set_pHYs(p, info, 1, 2, 1);
   png_set_invalid(p, info, PNG_INFO_bKGD);
   png_set_invalid(p, info, 0);
}

SCEN(s_srgb)
{
   png_set_sRGB(p, info, PNG_sRGB_INTENT_PERCEPTUAL);
   png_set_sRGB_gAMA_and_cHRM(p, info, PNG_sRGB_INTENT_SATURATION);
}
SCEN(s_chrm_fixed)
{
   png_set_cHRM_fixed(p, info, 31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000);
}
SCEN(s_chrm_float)
{
   png_set_cHRM(p, info, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06);
}
SCEN(s_chrm_float_overflow)
{
   png_set_cHRM(p, info, 0.3127, 0.329, 0.64, 0.33, 99999.0, 0.6, 0.15, 77777.0);
}
SCEN(s_chrm_xyz_fixed)
{
   png_set_cHRM_XYZ_fixed(p, info, 41239, 21264, 1933, 35758, 71517, 11919, 18048, 7219, 95053);
}
SCEN(s_chrm_xyz_float)
{
   png_set_cHRM_XYZ(p, info, 0.41239, 0.21264, 0.01933, 0.35758, 0.71517, 0.11919, 0.18048, 0.07219, 0.95053);
}
SCEN(s_chrm_xyz_bad)
{
   png_set_cHRM_XYZ_fixed(p, info, 0, 0, 0, 0, 0, 0, 0, 0, 0);
}
SCEN(s_chrm_xyz_bad_benign)
{
   png_set_benign_errors(p, 1);
   png_set_cHRM_XYZ_fixed(p, info, 0, 0, 0, 0, 0, 0, 0, 0, 0);
}
SCEN(s_gama)
{
   png_set_gAMA_fixed(p, info, 45455);
   png_set_gAMA(p, info, 0.5);
}
SCEN(s_gama_overflow) { png_set_gAMA(p, info, 99999.0); }

SCEN(s_cicp)
{
   png_set_cICP(p, info, 1, 13, 0, 1);
   png_set_cICP(p, info, 9, 16, 2, 0);
}
SCEN(s_cicp_bad) { png_set_cICP(p, info, 9, 16, 2, 0); }
SCEN(s_clli)
{
   png_set_cLLI_fixed(p, info, 1000, 400);
   png_set_cLLI(p, info, 0.5, 0.25);
}
SCEN(s_clli_over) { png_set_cLLI_fixed(p, info, 0x80000000U, 400); }
SCEN(s_clli_over_float) { png_set_cLLI(p, info, 300000.0, 400.0); }
SCEN(s_mdcv)
{
   png_set_mDCV_fixed(p, info, 31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 10000000, 50);
   png_set_mDCV(p, info, 0.3127, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, 1000.0, 0.005);
}
SCEN(s_mdcv_bad_chrm) { png_set_mDCV_fixed(p, info, 31270, 32900, -2, 32000, 26500, 69000, 15000, 6000, 1, 1); }
SCEN(s_mdcv_bad_chrm_big) { png_set_mDCV_fixed(p, info, 31270, 32900, 140000, 32000, 26500, 69000, 15000, 6000, 1, 1); }
SCEN(s_mdcv_bad_light) { png_set_mDCV_fixed(p, info, 31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000, 0x80000000U, 1); }
SCEN(s_mdcv_overflow_float) { png_set_mDCV(p, info, 0.3127, 0.329, 0.68, 0.32, 0.265, 0.69, 0.15, 0.06, -1.0, 0.005); }

SCEN(s_exif)
{
   png_byte ex[6] = {'M', 'M', 0, 42, 0, 8};
   png_set_eXIf(p, info, ex);
   png_set_eXIf_1(p, info, 6, ex);
   png_set_eXIf_1(p, info, 3, ex);
}
SCEN(s_exif_wrote)
{
   png_byte ex[6] = {'M', 'M', 0, 42, 0, 8};
   p->mode |= PNG_WROTE_eXIf;
   png_set_eXIf_1(p, info, 6, ex);
}
SCEN(s_exif_failalloc)
{
   png_byte ex[6] = {'M', 'M', 0, 42, 0, 8};
   png_set_eXIf_1(p, info, 6, ex);
}
SCEN(s_get_exif_warn)
{
   png_bytep ex = NULL;
   png_get_eXIf(p, info, &ex);
}

SCEN(s_iccp)
{
   png_byte prof[8] = {0, 0, 1, 0, 'a', 'b', 'c', 'd'};
   png_set_iCCP(p, info, "sRGB profile", 0, prof, 8);
   png_set_iCCP(p, info, "second", 0, prof, 5);
}
SCEN(s_iccp_bad_comp)
{
   png_byte prof[8] = {0, 0, 1, 0, 'a', 'b', 'c', 'd'};
   png_set_iCCP(p, info, "x", 1, prof, 8);
}
SCEN(s_iccp_bad_comp_benign)
{
   png_byte prof[8] = {0, 0, 1, 0, 'a', 'b', 'c', 'd'};
   png_set_benign_errors(p, 1);
   png_set_iCCP(p, info, "x", 1, prof, 8);
}
SCEN(s_iccp_failalloc_name)
{
   png_byte prof[8] = {0, 0, 1, 0, 'a', 'b', 'c', 'd'};
   png_set_iCCP(p, info, "a rather long profile name", 0, prof, 8);
}
SCEN(s_iccp_failalloc_profile)
{
   png_byte prof[64] = {0, 0, 1, 0, 'a', 'b', 'c', 'd'};
   png_set_iCCP(p, info, "n", 0, prof, 64);
}

SCEN(s_pcal)
{
   png_charp params[2] = {(png_charp)"1.5", (png_charp)"-2e3"};
   png_charp one[1] = {(png_charp)"7"};
   png_set_pCAL(p, info, "purpose", -10, 20, 3, 2, "units", params);
   png_set_pCAL(p, info, "again", 1, 2, 0, 1, "u", one);
   png_set_pCAL(p, info, "none", 1, 2, 1, 0, "u", NULL);
}
SCEN(s_pcal_bad_type) { png_set_pCAL(p, info, "purpose", 0, 1, 4, 0, "u", NULL); }
SCEN(s_pcal_bad_type_neg) { png_set_pCAL(p, info, "purpose", 0, 1, -1, 0, "u", NULL); }
SCEN(s_pcal_bad_nparams)
{
   png_charp params[1] = {(png_charp)"1"};
   png_set_pCAL(p, info, "purpose", 0, 1, 0, 256, "u", params);
}
SCEN(s_pcal_bad_nparams_neg) { png_set_pCAL(p, info, "purpose", 0, 1, 0, -1, "u", NULL); }
SCEN(s_pcal_bad_param)
{
   png_charp params[2] = {(png_charp)"1.5", (png_charp)"abc"};
   png_set_pCAL(p, info, "purpose", 0, 1, 2, 2, "u", params);
}
SCEN(s_pcal_null_param)
{
   png_charp params[2] = {(png_charp)"1.5", NULL};
   png_set_pCAL(p, info, "purpose", 0, 1, 2, 2, "u", params);
}
SCEN(s_pcal_null_params_array) { png_set_pCAL(p, info, "purpose", 0, 1, 2, 2, "u", NULL); }
SCEN(s_pcal_failalloc_purpose) { png_set_pCAL(p, info, "a long purpose string", 0, 1, 0, 0, "u", NULL); }
SCEN(s_pcal_failalloc_units) { png_set_pCAL(p, info, "pur", 0, 1, 0, 0, "a long units string here", NULL); }
SCEN(s_pcal_failalloc_params)
{
   png_charp params[3] = {(png_charp)"1", (png_charp)"2", (png_charp)"3"};
   png_set_pCAL(p, info, "pur", 0, 1, 0, 3, "u", params);
}
SCEN(s_pcal_failalloc_param)
{
   png_charp params[2] = {(png_charp)"1", (png_charp)"1234567890123456789012345678901234567890"};
   png_set_pCAL(p, info, "pur", 0, 1, 0, 2, "u", params);
}

SCEN(s_scal_s)
{
   png_set_sCAL_s(p, info, 1, "1.5", "2.25");
   png_set_sCAL_s(p, info, 2, "1e3", "5");
}
SCEN(s_scal_bad_unit) { png_set_sCAL_s(p, info, 3, "1.5", "2.25"); }
SCEN(s_scal_bad_unit0) { png_set_sCAL_s(p, info, 0, "1.5", "2.25"); }
SCEN(s_scal_neg_width) { png_set_sCAL_s(p, info, 1, "-1.5", "2.25"); }
SCEN(s_scal_empty_width) { png_set_sCAL_s(p, info, 1, "", "2.25"); }
SCEN(s_scal_null_width) { png_set_sCAL_s(p, info, 1, NULL, "2.25"); }
SCEN(s_scal_bad_width) { png_set_sCAL_s(p, info, 1, "1.5x", "2.25"); }
SCEN(s_scal_bad_height) { png_set_sCAL_s(p, info, 1, "1.5", "2.2.5"); }
SCEN(s_scal_null_height) { png_set_sCAL_s(p, info, 1, "1.5", NULL); }
SCEN(s_scal_neg_height) { png_set_sCAL_s(p, info, 1, "1.5", "-2"); }
SCEN(s_scal_double)
{
   png_set_sCAL(p, info, 1, 1.5, 2.25);
   png_set_sCAL(p, info, 2, 0.000123456789, 123456789.0);
}
SCEN(s_scal_double_bad)
{
   png_set_sCAL(p, info, 1, 0.0, 2.25);
   png_set_sCAL(p, info, 1, 1.0, -2.25);
   png_set_sCAL(p, info, 1, -1.0, 2.25);
}
SCEN(s_scal_fixed)
{
   png_set_sCAL_fixed(p, info, 1, 150000, 225000);
   png_set_sCAL_fixed(p, info, 2, 1, 2147483647);
}
SCEN(s_scal_fixed_bad)
{
   png_set_sCAL_fixed(p, info, 1, 0, 225000);
   png_set_sCAL_fixed(p, info, 1, 225000, -1);
}
SCEN(s_scal_failalloc_w) { png_set_sCAL_s(p, info, 1, "123456789012345", "1"); }
SCEN(s_scal_failalloc_h) { png_set_sCAL_s(p, info, 1, "1", "123456789012345"); }

SCEN(s_phys_offs_time)
{
   png_time t1, t2;
   memset(&t1, 0, sizeof t1); memset(&t2, 0, sizeof t2);
   t1.year = 2026; t1.month = 12; t1.day = 15; t1.hour = 23; t1.minute = 59; t1.second = 60;
   png_set_pHYs(p, info, 2835, 2835, PNG_RESOLUTION_METER);
   png_set_oFFs(p, info, -5, 7, PNG_OFFSET_MICROMETER);
   png_set_tIME(p, info, &t1);
   (void)t2;
}
SCEN(s_phys_dpi)
{
   png_set_pHYs(p, info, 3937, 7874, PNG_RESOLUTION_METER);
}
SCEN(s_phys_unknown_unit)
{
   png_set_pHYs(p, info, 1, 2, PNG_RESOLUTION_UNKNOWN);
   png_set_oFFs(p, info, 10, 20, PNG_OFFSET_PIXEL);
}
SCEN(s_phys_overflow)
{
   png_set_pHYs(p, info, 0x80000001U, 0x7fffffffU, PNG_RESOLUTION_METER);
   png_set_oFFs(p, info, 2147483647, -2147483647, PNG_OFFSET_MICROMETER);
}
SCEN(s_time_bad)
{
   png_time t; memset(&t, 0, sizeof t);
   t.year = 2026; t.month = 13; t.day = 1;
   png_set_tIME(p, info, &t);
   t.month = 1; t.day = 0; png_set_tIME(p, info, &t);
   t.day = 32; png_set_tIME(p, info, &t);
   t.day = 31; t.hour = 24; png_set_tIME(p, info, &t);
   t.hour = 23; t.minute = 60; png_set_tIME(p, info, &t);
   t.minute = 59; t.second = 61; png_set_tIME(p, info, &t);
}
SCEN(s_time_wrote)
{
   png_time t; memset(&t, 0, sizeof t);
   t.year = 2026; t.month = 1; t.day = 1;
   p->mode |= PNG_WROTE_tIME;
   png_set_tIME(p, info, &t);
}

SCEN(s_rows)
{
   static png_byte r0[4], r1[4]; static png_bytep rows[2];
   rows[0] = r0; rows[1] = r1;
   png_set_rows(p, info, rows);
   png_set_rows(p, info, rows);
   png_set_rows(p, info, NULL);
}

SCEN(s_cbs)
{
   png_set_compression_buffer_size(p, 4096);
   png_set_compression_buffer_size(p, 100000);
}
SCEN(s_cbs_zero) { png_set_compression_buffer_size(p, 0); }
SCEN(s_cbs_huge) { png_set_compression_buffer_size(p, 0x80000000U); }
SCEN(s_cbs_small) { png_set_compression_buffer_size(p, 5); png_set_compression_buffer_size(p, 6); }
SCEN(s_cbs_owner) { p->zowner = 0x49444154U; png_set_compression_buffer_size(p, 4096); }

static void kw(png_structp p, const char *key)
{
   png_byte nk[80]; png_uint_32 n;
   memset(nk, 0xAA, sizeof nk);
   n = png_check_keyword(p, key, nk);
   printf("kw len=%u\n", n);
   if (key != NULL) pcs(" in", key);
   ps(" out", nk, strlen((char *)nk));
}
SCEN(s_keyword)
{
   kw(p, NULL);
   kw(p, "");
   kw(p, "Title");
   kw(p, "  lead");
   kw(p, "trail  ");
   kw(p, "in  ner   multi");
   kw(p, "tab\there");
   kw(p, "\x01\x02 x");
   kw(p, "bad\x7f" "char");
   kw(p, "nb\xa0space");
   kw(p, "high\xe9");
   kw(p, "   ");
   kw(p, "\x01");
   kw(p, "12345678901234567890123456789012345678901234567890123456789012345678901234567890123");
   kw(p, "1234567890123456789012345678901234567890123456789012345678901234567890123456789");
   kw(p, "123456789012345678901234567890123456789012345678901234567890123456789012345678 ");
   kw(p, "123456789012345678901234567890123456789012345678901234567890123456789012345678  x");
}

SCEN(s_mem_internal)
{
   png_malloc_array(p, 0, 4);
}
SCEN(s_mem_internal2) { png_malloc_array(p, 4, 0); }
SCEN(s_mem_realloc_internal) { png_realloc_array(p, NULL, 3, 1, 4); }
SCEN(s_mem_realloc_internal2) { png_realloc_array(p, NULL, 0, 0, 4); }
SCEN(s_mem_realloc_internal3) { png_realloc_array(p, NULL, -1, 1, 4); }
SCEN(s_mem_malloc_fail)
{
   void *v = png_malloc(p, 10);
   printf("malloc10=%d\n", v != NULL);
   png_free(p, v);
   v = png_malloc(p, 100);
   printf("malloc100=%d\n", v != NULL);
}
SCEN(s_mem_calloc_fail)
{
   unsigned char *v = png_calloc(p, 8);
   printf("calloc8=%d %d\n", v != NULL, v ? v[7] : -1);
   png_free(p, v);
   v = png_calloc(p, 100);
   printf("calloc100=%d\n", v != NULL);
}
SCEN(s_mem_warn_fail)
{
   void *v = png_malloc_warn(p, 10);
   printf("warn10=%d\n", v != NULL);
   png_free(p, v);
   v = png_malloc_warn(p, 100);
   printf("warn100=%d\n", v != NULL);
}
SCEN(s_mem_array_limits)
{
   void *v = png_malloc_array(p, 4, 8);
   printf("arr=%d\n", v != NULL); png_free(p, v);
   v = png_malloc_array(p, 5, 8);
   printf("arr=%d\n", v != NULL); png_free(p, v);
   v = png_malloc_array(p, 6, 8);
   printf("arr=%d\n", v != NULL); png_free(p, v);
   v = png_malloc_array(p, 0x7fffffff, 0x40000000);
   printf("arr_big=%d\n", v != NULL); png_free(p, v);
   {
      char old[16]; memset(old, 7, sizeof old);
      v = png_realloc_array(p, old, 2, 2, 8);
      printf("realloc=%d\n", v != NULL);
      if (v) { ps(" data", v, 32); png_free(p, v); }
      v = png_realloc_array(p, old, 2, 3, 8);
      printf("realloc=%d\n", v != NULL); png_free(p, v);
      v = png_realloc_array(p, old, 2, 4, 8);
      printf("realloc=%d\n", v != NULL); png_free(p, v);
      v = png_realloc_array(p, old, 2, 0x7fffffff, 8);
      printf("realloc_big=%d\n", v != NULL); png_free(p, v);
   }
}
SCEN(s_mem_mem_ptr)
{
   png_set_mem_fn(p, (png_voidp)0x1234, my_malloc, my_free);
   printf("mem_ptr=%p\n", png_get_mem_ptr(p));
}

static void rd_mem_fn(png_structp p, png_bytep data, size_t length)
{
   static const unsigned char src[8] = {1, 2, 3, 4, 5, 6, 7, 8};
   size_t *pos = (size_t *)png_get_io_ptr(p);
   if (*pos + length > sizeof src) png_error(p, "custom short read");
   memcpy(data, src + *pos, length);
   *pos += length;
}
SCEN(s_rio_custom)
{
   static size_t pos; unsigned char buf[4];
   pos = 0;
   png_set_read_fn(p, &pos, rd_mem_fn);
   png_read_data(p, buf, 4); ps("rd1", buf, 4);
   png_read_data(p, buf, 4); ps("rd2", buf, 4);
   png_read_data(p, buf, 1);
}
SCEN(s_rio_null_fn)
{
   unsigned char buf[4];
   p->read_data_fn = NULL;
   png_read_data(p, buf, 4);
}
SCEN(s_rio_write_fn_set)
{
   png_set_write_fn(p, NULL, rd_mem_fn, NULL);
   png_set_read_fn(p, NULL, rd_mem_fn);
   printf("write_fn_null=%d flush_null=%d\n", p->write_data_fn == NULL, p->output_flush_fn == NULL);
}
SCEN(s_rio_default_file)
{
   FILE *f = tmpfile(); unsigned char buf[8];
   const unsigned char src[5] = {9, 8, 7, 6, 5};
   fwrite(src, 1, 5, f); rewind(f);
   png_init_io(p, f);
   png_read_data(p, buf, 3); ps("rd1", buf, 3);
   png_read_data(p, buf, 2); ps("rd2", buf, 2);
   png_read_data(p, buf, 1);
}
SCEN(s_rio_default_short)
{
   FILE *f = tmpfile(); unsigned char buf[8];
   const unsigned char src[5] = {9, 8, 7, 6, 5};
   fwrite(src, 1, 5, f); rewind(f);
   png_init_io(p, f);
   png_read_data(p, buf, 8);
}
