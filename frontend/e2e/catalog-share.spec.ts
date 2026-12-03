import { test, expect } from './fixtures'
import { readFile } from 'node:fs/promises'

// A share import adds new records, so use a separate worker catalog from browsing tests.
test.use({ catalogSample: 'single-original' })

test('settings resumes a ZIP after refresh and requires approval in the preview', async ({ page, mockApi }) => {
  test.skip(mockApi, 'Whole-catalog sharing needs the persistent backend')
  await page.goto('/#settings')
  const share = page.getByRole('region', { name: '整库分享' })
  await share.getByRole('button', { name: '导出 ZIP' }).click()
  const downloadEvent = page.waitForEvent('download')
  await share.getByRole('link', { name: '下载 ZIP' }).click()
  const download = await downloadEvent
  const bytes = await readFile(await download.path())
  const name = download.suggestedFilename()

  const started = await page.request.post('/api/share/imports', { data: { filename: name, size: bytes.length } })
  expect(started.status()).toBe(201)
  const { id } = await started.json()
  const first = await page.request.put(`/api/share/jobs/${id}/upload`, {
    headers: { 'Content-Type': 'application/octet-stream', 'Upload-Offset': '0' },
    data: bytes.subarray(0, 64),
  })
  expect(first.status()).toBe(204)
  await page.reload()
  const resume = share.getByRole('button', { name: '继续上传' })
  await expect(resume).toBeVisible()
  const chooserEvent = page.waitForEvent('filechooser')
  await resume.click()
  const chooser = await chooserEvent
  await chooser.setFiles({ name, mimeType: 'application/zip', buffer: bytes })
  await share.getByRole('button', { name: '查看导入预览' }).click()
  const preview = page.getByRole('dialog', { name: '导入预览' })
  await expect(preview.getByRole('definition').filter({ hasText: /^1$/ }).first()).toBeVisible()
  await preview.getByRole('button', { name: '返回' }).click()
  await expect(share.getByRole('button', { name: '查看导入预览' })).toBeVisible()

  await page.setViewportSize({ width: 320, height: 780 })
  await share.getByRole('button', { name: '查看导入预览' }).click()
  await expect(preview.getByRole('button', { name: '确认入库' })).toBeInViewport()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
  await preview.getByRole('button', { name: '确认入库' }).click()
  await expect(preview).not.toBeVisible()
  await expect(share.getByRole('listitem').filter({ hasText: /导入 · 已完成/ })).toBeVisible()
})
